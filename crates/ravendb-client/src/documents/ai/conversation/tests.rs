//! Tests of `AiConversation` without a server: a test server answers each turn with a scripted
//! response, through the real `RunConversationCommand` (its request is built and parsed, its
//! response read, streamed or not).
//!
//! Tests ported from the MIT Node.js (`test/Ported/Documents/Operations/AiConversationTest.ts`,
//! `AiArtificialActionsTest.ts`) and Java (`AiConversationTests.java`) clients name their
//! source; those clients stub the turn (`_runInternal`) or call the registered invocation
//! directly, where these tests run the turns. The others follow C#'s `AiConversation` at
//! 7.2.11.
//!
//! Not ported: the Node.js checks of a missing stream, callback or content type: the content
//! and the callback are required arguments, and C# doesn't check the content type. RDBC-1212 (a
//! consumed attachment stream) is `a_stream_that_was_already_sent_is_refused`. The `AiUsage.getUsageDifference`
//! tests are about a Node.js helper the conversation doesn't use. The Node.js check that
//! `runWithSchema({})` is rejected: C# sends empty output options (see
//! `empty_output_options_are_sent_as_they_are`).

use super::*;
use crate::documents::DocumentStore;
use crate::documents::commands::batches::test_multipart::sent_parts;
use crate::http::{RavenRequest, RavenResponse, StreamBody};
use http::{HeaderMap, StatusCode};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::convert::Infallible;
use std::time::Duration;

const URL: &str = "http://127.0.0.1:8080";
const AGENT: &str = "agents/1-A";

fn store() -> DocumentStore {
    DocumentStore::builder()
        .urls([URL])
        .database("db")
        .initialize()
        .unwrap()
}

fn new_conversation(conversation_id: &str) -> AiConversation {
    store()
        .ai()
        .conversation(AGENT, conversation_id, None, None)
        .unwrap()
}

// ----- The test server -----

/// What the test server answers to one turn.
enum Reply {
    /// The turn's result (status 200).
    Result(Value),
    /// A streamed turn: the chunks (each sent as a JSON string on a line), then the result.
    Streamed(Vec<&'static str>, Value),
    /// An error status and the server's error object.
    Error(u16, Value),
}

/// A turn the conversation sent, as the test server got it.
#[derive(Debug, Clone)]
struct Sent {
    url: String,
    content_type: String,
    /// The turn's JSON: the first part of the multipart body, decompressed.
    body: Value,
    /// The second part, decompressed: `{"Commands":[…]}`.
    commands: Value,
    /// The attachments' contents: the parts after it.
    attachments: Vec<Vec<u8>>,
}

impl Sent {
    fn parse(request: &RavenRequest) -> Self {
        let content_type = request
            .headers
            .get(http::header::CONTENT_TYPE)
            .map(|value| value.to_str().unwrap().to_owned())
            .unwrap_or_default();
        // Reading the body takes its stream, as sending the request does.
        let parts = sent_parts(request);
        assert!(parts.len() >= 2, "{parts:?}");
        // The JSON parts are compressed as the conventions say (zstd by default) and say so;
        // the attachments are sent as they are.
        for part in &parts[..2] {
            assert_eq!(part.headers, ["Content-Encoding: zstd"]);
        }
        for part in &parts[2..] {
            assert_eq!(part.headers, ["Command-Type: AttachmentStream"]);
        }
        Self {
            url: request.url.clone(),
            content_type,
            body: parts[0].json(),
            commands: parts[1].json(),
            attachments: parts[2..].iter().map(|part| part.content.clone()).collect(),
        }
    }

    /// The query string parameter `name`, decoded; `None` when it isn't there.
    fn query(&self, name: &str) -> Option<String> {
        url::Url::parse(&self.url)
            .unwrap()
            .query_pairs()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.into_owned())
    }
}

type Requests = Arc<Mutex<Vec<Sent>>>;

fn response(status: u16, body: String) -> RavenResponse {
    RavenResponse::from_bytes(
        format!("{URL}/databases/db/ai/agent"),
        StatusCode::from_u16(status).unwrap(),
        HeaderMap::new(),
        body,
    )
}

/// Answers the conversation's turns with `replies`, in order, and records them. A turn beyond
/// the script fails the test.
fn serve(conversation: &mut AiConversation, replies: Vec<Reply>) -> Requests {
    let requests: Requests = Arc::default();
    let seen = Arc::clone(&requests);
    let mut replies: VecDeque<Reply> = replies.into();
    conversation.set_test_server(Box::new(move |request: &RavenRequest| {
        seen.lock().unwrap().push(Sent::parse(request));
        match replies
            .pop_front()
            .expect("the conversation sent more turns than scripted")
        {
            Reply::Result(result) => response(200, result.to_string()),
            Reply::Streamed(chunks, result) => {
                let mut body: String = chunks
                    .iter()
                    .map(|chunk| format!("{}\r\n", json!(chunk)))
                    .collect();
                body.push_str(&format!("{result}\r\n"));
                response(200, body)
            }
            Reply::Error(status, error) => response(status, error.to_string()),
        }
    }));
    requests
}

fn sent(requests: &Requests) -> Vec<Sent> {
    requests.lock().unwrap().clone()
}

/// A finished turn's result.
fn done(conversation_id: &str, answer: Value) -> Value {
    json!({
        "ConversationId": conversation_id,
        "ChangeVector": format!("A:1-{conversation_id}"),
        "Response": answer,
        "Usage": null,
        "Elapsed": "00:00:00.1000000",
        "ActionRequests": []
    })
}

/// A result that asks for actions: (name, tool id, arguments as JSON text).
fn actions(conversation_id: &str, requests: &[(&str, &str, &str)]) -> Value {
    let requests: Vec<Value> = requests
        .iter()
        .map(|(name, tool_id, arguments)| {
            json!({ "Name": name, "ToolId": tool_id, "Arguments": arguments, "Type": "UserAction" })
        })
        .collect();
    json!({
        "ConversationId": conversation_id,
        "ChangeVector": format!("A:2-{conversation_id}"),
        "Response": null,
        "Elapsed": "00:00:00.2000000",
        "ActionRequests": requests
    })
}

fn invalid_argument(error: Error) -> String {
    match error {
        Error::InvalidArgument { message } => message,
        other => panic!("expected InvalidArgument, got {other:?}"),
    }
}

fn invalid_operation(error: Error) -> String {
    match error {
        Error::InvalidOperation { message } => message,
        other => panic!("expected InvalidOperation, got {other:?}"),
    }
}

fn ok<T>(value: T) -> std::future::Ready<std::result::Result<T, Infallible>> {
    std::future::ready(Ok(value))
}

/// The JSON a response's text holds.
fn content_json(response: &Value) -> Value {
    serde_json::from_str(response["Content"].as_str().unwrap()).unwrap()
}

// ----- Opening a conversation -----

// Port of the Node.js client's AiConversationTest "conversation requires agentId and
// conversationId" and the Java client's
// AiConversationTests.conversationRequiresAgentIdAndConversationId (C#'s messages).
#[test]
fn the_agent_and_conversation_ids_are_required() {
    let store = store();
    let error = store
        .ai()
        .conversation("", "conv/1|", None, None)
        .unwrap_err();
    assert_eq!(invalid_argument(error), "agentId cannot be null or empty");
    let error = store
        .ai()
        .conversation("agent/1", "", None, None)
        .unwrap_err();
    assert_eq!(
        invalid_argument(error),
        "conversationId cannot be null or empty"
    );
}

// Port of the Node.js client's AiConversationTest "id should not be available before first run
// for new conversations" and the Java client's
// AiConversationTests.idShouldNotBeAvailableBeforeFirstRunForNewConversations; then the id the
// server gave it.
#[tokio::test]
async fn a_new_conversation_has_an_id_after_its_first_turn() {
    for new_id in ["conversations/1|", "conversations/"] {
        let mut conversation = new_conversation(new_id);
        let message = invalid_operation(conversation.id().unwrap_err());
        assert!(
            message.contains(
                "This is a new conversation, the ID wasn't set yet, you have to call run() first"
            ),
            "{message}"
        );
        let requests = serve(
            &mut conversation,
            vec![Reply::Result(done(
                "conversations/1-A",
                json!({ "Answer": "hi" }),
            ))],
        );
        conversation.set_user_prompt("hello").unwrap();
        conversation.run::<Value>().await.unwrap();
        assert_eq!(conversation.id().unwrap(), "conversations/1-A");
        assert_eq!(conversation.change_vector(), Some("A:1-conversations/1-A"));
        assert_eq!(
            sent(&requests)[0].query("conversationId").as_deref(),
            Some(new_id)
        );
    }

    // An existing conversation's id and change vector are known from the start.
    let conversation = store()
        .ai()
        .conversation(AGENT, "chats/7-A", None, Some("A:7-y"))
        .unwrap();
    assert_eq!(conversation.id().unwrap(), "chats/7-A");
    assert_eq!(conversation.change_vector(), Some("A:7-y"));
}

// Port of the Node.js client's AiConversationTest "requiredActions should throw before run" and
// the Java client's AiConversationTests.requiredActionsShouldThrowBeforeRun.
#[test]
fn required_actions_need_a_turn_first() {
    let conversation = new_conversation("conversations/2|");
    let message = invalid_operation(conversation.required_actions().unwrap_err());
    assert!(message.contains("You must call run() first."), "{message}");
}

#[test]
fn conversations_and_their_turns_are_send() {
    fn assert_send<T: Send>(_: &T) {}
    let mut conversation = new_conversation("conversations/");
    assert_send(&conversation);
    let run = conversation.run::<Value>();
    assert_send(&run);
    drop(run);
    let stream = conversation.stream::<Value, _, _, _>("Answer", |_: String| ok(()));
    assert_send(&stream);
    drop(stream);
    assert!(format!("{conversation:?}").contains("conversations/"));
}

// ----- Turns -----

// C#: every turn is a multipart request (its list of attachment commands is never null), with
// the creation options, the change vector and the flags.
#[tokio::test]
async fn every_turn_is_a_multipart_request_with_the_conversation_state() {
    let options = AiConversationCreationOptions::new()
        .add_parameter("company", "companies/1-A")
        .unwrap();
    let mut conversation = store()
        .ai()
        .conversation(AGENT, "chats/|", Some(options), Some("A:0-start"))
        .unwrap()
        .debug(true)
        .cancel_pending_action_tools(true);
    let requests = serve(
        &mut conversation,
        vec![
            Reply::Result(done("chats/1-A", json!({ "Answer": "one" }))),
            Reply::Result(done("chats/1-A", json!({ "Answer": "two" }))),
        ],
    );
    conversation.set_user_prompt("first").unwrap();
    let answer = conversation.run::<Value>().await.unwrap();
    assert_eq!(answer.answer, Some(json!({ "Answer": "one" })));
    conversation.set_user_prompt("second").unwrap();
    conversation.run::<Value>().await.unwrap();

    let requests = sent(&requests);
    assert_eq!(requests.len(), 2);
    for request in &requests {
        assert!(
            request.content_type.starts_with("multipart/mixed"),
            "{}",
            request.content_type
        );
        assert_eq!(request.commands, json!({ "Commands": [] }));
        assert!(request.attachments.is_empty());
        assert_eq!(request.query("agentId").as_deref(), Some(AGENT));
        assert_eq!(request.query("debug").as_deref(), Some("True"));
        assert_eq!(
            request.body["CreationOptions"]["Parameters"]["company"],
            json!({ "Value": "companies/1-A", "SendToModel": true })
        );
        assert_eq!(request.body.get("OutputOptions"), None);
    }
    let (first, second) = (&requests[0], &requests[1]);
    assert_eq!(first.query("conversationId").as_deref(), Some("chats/|"));
    assert_eq!(first.query("changeVector").as_deref(), Some("A:0-start"));
    // The first turn only.
    assert_eq!(
        first.query("cancelPendingActionTools").as_deref(),
        Some("True")
    );
    assert_eq!(
        first.body["UserPrompt"],
        json!([{ "type": "text", "text": "first" }])
    );
    assert_eq!(second.query("conversationId").as_deref(), Some("chats/1-A"));
    assert_eq!(
        second.query("changeVector").as_deref(),
        Some("A:1-chats/1-A")
    );
    assert_eq!(
        second.query("cancelPendingActionTools").as_deref(),
        Some("False")
    );
    assert_eq!(
        second.body["UserPrompt"],
        json!([{ "type": "text", "text": "second" }])
    );
}

// C#: after a finished turn, a run with nothing new to send makes no request. Artificial
// actions alone don't count, and wait for the next turn.
#[tokio::test]
async fn a_run_with_nothing_to_send_after_a_finished_turn_is_done() {
    let mut conversation = new_conversation("chats/");
    let requests = serve(
        &mut conversation,
        vec![
            Reply::Result(done("chats/1-A", json!({ "Answer": "one" }))),
            Reply::Result(done("chats/1-A", json!({ "Answer": "two" }))),
        ],
    );
    conversation.set_user_prompt("hello").unwrap();
    conversation.run::<Value>().await.unwrap();

    conversation
        .add_artificial_action_with_response("Preferences", "none")
        .unwrap();
    let answer = conversation.run::<Value>().await.unwrap();
    assert_eq!(answer.status, AiConversationResult::Done);
    assert_eq!(answer.answer, None);
    assert_eq!(sent(&requests).len(), 1);

    conversation.set_user_prompt("again").unwrap();
    conversation.run::<Value>().await.unwrap();
    let requests = sent(&requests);
    assert_eq!(requests.len(), 2);
    assert_eq!(
        requests[1].body["ArtificialActions"],
        json!([{ "ToolId": "Preferences", "Content": "none" }])
    );
}

// The first turn always goes to the server, even with nothing to send: it learns of the
// actions still pending.
#[tokio::test]
async fn the_first_turn_goes_to_the_server_even_without_a_prompt() {
    let mut conversation = store()
        .ai()
        .conversation(AGENT, "chats/5-A", None, None)
        .unwrap();
    let requests = serve(
        &mut conversation,
        vec![Reply::Result(actions(
            "chats/5-A",
            &[("Lookup", "call_1", "{}")],
        ))],
    );
    conversation
        .receive("Lookup", |_, _: Value| ok(()))
        .unwrap();
    let answer = conversation.run::<Value>().await.unwrap();
    assert_eq!(answer.status, AiConversationResult::ActionRequired);
    assert_eq!(sent(&requests)[0].body["UserPrompt"], json!([]));
    assert_eq!(
        conversation.required_actions().unwrap()[0].tool_id,
        "call_1"
    );
}

// C# clears the turn's prompt, responses, artificial actions and attachments whatever the
// outcome, and takes the actual change vector of a concurrency error.
#[tokio::test]
async fn a_failed_turn_clears_its_state_and_a_concurrency_error_updates_the_change_vector() {
    let mut conversation = store()
        .ai()
        .conversation(AGENT, "chats/1-A", None, Some("A:1-old"))
        .unwrap();
    let requests = serve(
        &mut conversation,
        vec![
            Reply::Error(
                409,
                json!({
                    "Url": "/databases/db/ai/agent",
                    "Type": "Raven.Client.Exceptions.ConcurrencyException",
                    "Message": "Optimistic concurrency violation",
                    "Error": "Raven.Client.Exceptions.ConcurrencyException: Optimistic concurrency violation",
                    "Id": "chats/1-A",
                    "ExpectedChangeVector": "A:1-old",
                    "ActualChangeVector": "A:9-new"
                }),
            ),
            Reply::Result(done("chats/1-A", json!({ "Answer": "ok" }))),
        ],
    );
    conversation.set_user_prompt("hello").unwrap();
    conversation.add_action_response("call_1", "42").unwrap();
    conversation
        .add_artificial_action_with_response("Preferences", "none")
        .unwrap();
    conversation
        .add_attachment("notes.txt", b"text".to_vec(), "text/plain")
        .unwrap();
    let error = conversation.run::<Value>().await.unwrap_err();
    assert!(error.is_concurrency(), "{error:?}");
    assert_eq!(conversation.change_vector(), Some("A:9-new"));
    assert!(conversation.prompt_parts.is_empty());
    assert!(conversation.responder.is_empty());
    assert!(conversation.artificial_actions.is_empty());
    assert!(conversation.attachment_commands.is_empty());

    conversation.set_user_prompt("hello again").unwrap();
    conversation.run::<Value>().await.unwrap();
    let requests = sent(&requests);
    assert_eq!(
        requests[1].query("changeVector").as_deref(),
        Some("A:9-new")
    );
    assert_eq!(requests[1].body["ActionResponses"], json!([]));
}

// ----- Answers -----

// Port of the Node.js client's AiConversationTest "AiAnswer should include usage metrics when
// provided by server" and "AiUsage should support reasoning tokens for o1/o3 models".
#[tokio::test]
async fn answers_carry_the_turns_usage_and_elapsed_time() {
    let mut conversation = new_conversation("conversations/20|");
    serve(
        &mut conversation,
        vec![Reply::Result(json!({
            "ConversationId": "conversations/20-A",
            "Response": { "result": "complex reasoning answer" },
            "Usage": {
                "PromptTokens": 100, "CompletionTokens": 150, "TotalTokens": 250,
                "CachedTokens": 20, "ReasoningTokens": 50
            },
            "Elapsed": "00:00:02",
            "ActionRequests": []
        }))],
    );
    conversation.set_user_prompt("think").unwrap();
    let answer = conversation.run::<Value>().await.unwrap();
    assert_eq!(answer.status, AiConversationResult::Done);
    assert_eq!(answer.answer.unwrap()["result"], "complex reasoning answer");
    let usage = answer.usage.unwrap();
    assert_eq!(usage.prompt_tokens, 100);
    assert_eq!(usage.completion_tokens, 150);
    assert_eq!(usage.total_tokens, 250);
    assert_eq!(usage.cached_tokens, 20);
    assert_eq!(usage.reasoning_tokens, 50);
    assert_eq!(answer.elapsed, Duration::from_secs(2));
}

// Port of the Node.js client's AiConversationTest "AiAnswer should handle missing usage and
// elapsed fields gracefully" (a missing elapsed time is zero, as C# reads it).
#[tokio::test]
async fn answers_without_usage_or_elapsed_time() {
    let mut conversation = new_conversation("conversations/21|");
    serve(
        &mut conversation,
        vec![Reply::Result(json!({
            "ConversationId": "conversations/21-A",
            "Response": { "result": "test answer" }
        }))],
    );
    conversation.set_user_prompt("hi").unwrap();
    let answer = conversation.run::<Value>().await.unwrap();
    assert_eq!(answer.status, AiConversationResult::Done);
    assert!(answer.answer.is_some());
    assert_eq!(answer.usage, None);
    assert_eq!(answer.elapsed, Duration::ZERO);
}

// Port of the Node.js client's AiConversationTest "AiAnswer usage metrics should reflect
// per-turn data, not cumulative".
#[tokio::test]
async fn each_answer_has_its_own_turns_usage() {
    let mut conversation = new_conversation("conversations/22|");
    let turn = |step: i64, prompt: i64, total: i64, elapsed: &str| {
        Reply::Result(json!({
            "ConversationId": "conversations/22-A",
            "Response": { "step": step },
            "Usage": { "PromptTokens": prompt, "CompletionTokens": total - prompt, "TotalTokens": total },
            "TotalUsage": { "PromptTokens": 110, "CompletionTokens": 55, "TotalTokens": 165 },
            "Elapsed": elapsed,
            "ActionRequests": []
        }))
    };
    serve(
        &mut conversation,
        vec![
            turn(1, 50, 75, "00:00:00.5000000"),
            turn(2, 60, 90, "00:00:00.6000000"),
        ],
    );
    conversation.set_user_prompt("first turn").unwrap();
    let first = conversation.run::<Value>().await.unwrap();
    assert_eq!(first.usage.unwrap().prompt_tokens, 50);
    assert_eq!(first.usage.unwrap().total_tokens, 75);
    assert_eq!(first.elapsed, Duration::from_millis(500));
    conversation.set_user_prompt("second turn").unwrap();
    let second = conversation.run::<Value>().await.unwrap();
    assert_eq!(second.usage.unwrap().prompt_tokens, 60);
    assert_eq!(second.usage.unwrap().total_tokens, 90);
    assert_eq!(second.elapsed, Duration::from_millis(600));
}

// ----- Prompts -----

// Port of the Node.js client's AiConversationTest "setUserPrompt clears previous prompts and
// sets new one" and "addUserPrompt accepts multiple prompts and builds array".
#[tokio::test]
async fn prompts_are_set_or_added_as_text_parts() {
    let mut conversation = new_conversation("conversations/17|");
    let requests = serve(
        &mut conversation,
        vec![
            Reply::Result(done("conversations/17-A", json!({}))),
            Reply::Result(done("conversations/17-A", json!({}))),
        ],
    );
    conversation.add_user_prompt(["first prompt"]).unwrap();
    conversation.add_user_prompt(["second prompt"]).unwrap();
    assert_eq!(conversation.prompt_parts.len(), 2);
    conversation.set_user_prompt("new prompt").unwrap();
    conversation.run::<Value>().await.unwrap();

    conversation.add_user_prompt(["first part"]).unwrap();
    conversation
        .add_user_prompt(["second part", "third part", "fourth part"])
        .unwrap();
    conversation.run::<Value>().await.unwrap();

    let requests = sent(&requests);
    assert_eq!(
        requests[0].body["UserPrompt"],
        json!([{ "type": "text", "text": "new prompt" }])
    );
    assert_eq!(
        requests[1].body["UserPrompt"],
        json!([
            { "type": "text", "text": "first part" },
            { "type": "text", "text": "second part" },
            { "type": "text", "text": "third part" },
            { "type": "text", "text": "fourth part" }
        ])
    );
}

// Port of the Node.js client's AiConversationTest "addUserPrompt validates empty prompts" (C#'s
// messages; the parts before an empty one stay added, as in C#).
#[test]
fn empty_prompts_are_rejected() {
    let mut conversation = new_conversation("conversations/19|");
    let error = conversation.add_user_prompt([""]).unwrap_err();
    assert_eq!(invalid_argument(error), "prompt cannot be null or empty");
    let error = conversation
        .add_user_prompt(["valid", "", "another"])
        .unwrap_err();
    assert_eq!(invalid_argument(error), "prompt cannot be null or empty");
    assert_eq!(conversation.prompt_parts, vec![ContentPart::text("valid")]);
    let error = conversation.set_user_prompt("").unwrap_err();
    assert_eq!(
        invalid_argument(error),
        "userPrompt cannot be null or empty"
    );
}

// ----- Action responses -----

// Port of the Node.js client's AiConversationTest "addActionResponse validates inputs and
// accepts string/object" and the Java client's
// AiConversationTests.addActionResponseValidatesInputsAndAcceptsStringOrObject.
#[tokio::test]
async fn action_responses_are_validated_and_sent_as_text_or_json() {
    let mut conversation = new_conversation("conversations/3|");
    let error = conversation.add_action_response("", "x").unwrap_err();
    assert_eq!(invalid_argument(error), "toolId cannot be null or empty");
    let error = conversation.add_action_response("t1", "").unwrap_err();
    assert_eq!(
        invalid_argument(error),
        "actionResponse cannot be null or empty"
    );
    let error = conversation
        .add_action_response_json("t1", &Option::<i32>::None)
        .unwrap_err();
    assert!(
        invalid_argument(error).contains("Action response for 't1' cannot be null."),
        "null"
    );

    conversation
        .add_action_response("tool1", "some response")
        .unwrap();
    conversation
        .add_action_response_json("tool2", &json!({ "ok": true, "count": 1 }))
        .unwrap();
    let requests = serve(
        &mut conversation,
        vec![Reply::Result(done("conversations/3-A", json!({})))],
    );
    conversation.run::<Value>().await.unwrap();
    let responses = sent(&requests)[0].body["ActionResponses"].clone();
    assert_eq!(
        responses[0],
        json!({ "ToolId": "tool1", "Content": "some response" })
    );
    assert_eq!(responses[1]["ToolId"], "tool2");
    assert_eq!(
        content_json(&responses[1]),
        json!({ "ok": true, "count": 1 })
    );
}

// Port of the Node.js client's AiConversationTest "addActionResponse should throw on duplicate
// toolId" and the Java client's AiConversationTests.addActionResponseShouldRejectDuplicateToolId.
#[test]
fn a_tool_call_gets_one_response() {
    let mut conversation = new_conversation("conversations/3a|");
    conversation
        .add_action_response("tool1", "first response")
        .unwrap();
    let message = invalid_operation(
        conversation
            .add_action_response("tool1", "second response")
            .unwrap_err(),
    );
    assert!(
        message.contains("An action response for tool-id 'tool1' was already added"),
        "{message}"
    );
    // Through a responder too.
    let responder = conversation.responder();
    assert!(responder.add_action_response("tool1", "third").is_err());
    conversation
        .add_action_response("tool2", "other response")
        .unwrap();
    assert!(format!("{responder:?}").contains("tool2"));
}

// ----- Artificial actions -----

// Port of the Node.js client's AiArtificialActionsTest "addArtificialActionWithResponse
// validates inputs" (C#'s messages) and "addArtificialActionWithResponseObject serializes
// objects using JSON when no mapper is configured".
#[tokio::test]
async fn artificial_actions_are_validated_and_sent_with_the_next_turn() {
    let mut conversation = new_conversation("conversations/100|");
    let error = conversation
        .add_artificial_action_with_response("", "x")
        .unwrap_err();
    assert_eq!(invalid_argument(error), "toolId cannot be null or empty");
    let error = conversation
        .add_artificial_action_with_response("tool-1", "")
        .unwrap_err();
    assert_eq!(
        invalid_argument(error),
        "actionResponse cannot be null or empty"
    );
    let error = conversation
        .add_artificial_action_with_response_json("tool-1", &())
        .unwrap_err();
    assert!(invalid_argument(error).contains("cannot be null"));

    conversation
        .add_artificial_action_with_response("tool-1", "some result")
        .unwrap();
    conversation
        .add_artificial_action_with_response_json(
            "GetUserPreferences",
            &json!({ "recommend": false, "reason": "too expensive" }),
        )
        .unwrap();
    conversation.set_user_prompt("recommend something").unwrap();
    let requests = serve(
        &mut conversation,
        vec![Reply::Result(done("conversations/100-A", json!({})))],
    );
    conversation.run::<Value>().await.unwrap();
    let artificial = sent(&requests)[0].body["ArtificialActions"].clone();
    assert_eq!(
        artificial[0],
        json!({ "ToolId": "tool-1", "Content": "some result" })
    );
    assert_eq!(artificial[1]["ToolId"], "GetUserPreferences");
    assert_eq!(
        content_json(&artificial[1]),
        json!({ "recommend": false, "reason": "too expensive" })
    );
}

// ----- Attachments -----

// Port of the Node.js client's AiConversationTest addAttachment_validatesName,
// copyAttachmentFrom_validatesSourceDocumentId and copyAttachmentFrom_validatesFileName (C#'s
// messages); then the commands and contents sent with the next turn.
#[tokio::test]
async fn attachments_are_validated_and_sent_with_the_next_turn() {
    let mut conversation = new_conversation("conversations/att1|");
    let error = conversation
        .add_attachment("", b"data".to_vec(), "image/png")
        .unwrap_err();
    assert_eq!(
        invalid_argument(error),
        "Value cannot be null. (Parameter 'name')"
    );
    let error = conversation
        .copy_attachment_from("", "file.png")
        .unwrap_err();
    assert_eq!(
        invalid_argument(error),
        "sourceDocumentId cannot be null or empty"
    );
    let error = conversation.copy_attachment_from("docs/1", "").unwrap_err();
    assert_eq!(invalid_argument(error), "fileName cannot be null or empty");

    conversation
        .add_attachment("budget.csv", b"month,amount\njan,10".to_vec(), "text/csv")
        .unwrap();
    conversation
        .copy_attachment_from("invoices/1-A", "invoice.pdf")
        .unwrap();
    conversation.set_user_prompt("summarize").unwrap();
    let requests = serve(
        &mut conversation,
        vec![
            Reply::Result(done("conversations/1-A", json!({}))),
            Reply::Result(done("conversations/1-A", json!({}))),
        ],
    );
    conversation.run::<Value>().await.unwrap();
    conversation.set_user_prompt("thanks").unwrap();
    conversation.run::<Value>().await.unwrap();

    let requests = sent(&requests);
    let commands = requests[0].commands["Commands"].as_array().unwrap();
    assert_eq!(commands.len(), 2);
    assert_eq!(commands[0]["Id"], "__this__");
    assert_eq!(commands[0]["Name"], "budget.csv");
    assert_eq!(commands[0]["ContentType"], "text/csv");
    assert_eq!(commands[0]["Type"], "AttachmentPUT");
    assert_eq!(commands[1]["Id"], "invoices/1-A");
    assert_eq!(commands[1]["Name"], "invoice.pdf");
    assert_eq!(commands[1]["DestinationId"], "__this__");
    assert_eq!(commands[1]["DestinationName"], "invoice.pdf");
    assert_eq!(commands[1]["Type"], "AttachmentCOPY");
    assert_eq!(
        requests[0].attachments,
        vec![b"month,amount\njan,10".to_vec()]
    );
    // Sent once.
    assert_eq!(requests[1].commands, json!({ "Commands": [] }));
}

// An attachment from a stream is read while its turn is sent.
#[tokio::test]
async fn an_attachment_from_a_stream_is_read_when_the_turn_is_sent() {
    let mut conversation = new_conversation("conversations/att2|");
    let stream = StreamBody::from_reader(&b"streamed"[..]);
    conversation
        .add_attachment("notes.txt", stream.clone(), "text/plain")
        .unwrap();
    conversation
        .add_attachment("more.txt", "from memory", "text/plain")
        .unwrap();
    assert!(!stream.is_consumed());
    conversation.set_user_prompt("summarize").unwrap();
    let requests = serve(
        &mut conversation,
        vec![Reply::Result(done("conversations/1-A", json!({})))],
    );
    conversation.run::<Value>().await.unwrap();
    assert!(stream.is_consumed());
    let requests = sent(&requests);
    assert_eq!(
        requests[0].attachments,
        vec![b"streamed".to_vec(), b"from memory".to_vec()]
    );
}

// The Node.js client's RDBC_1212 "ai conversation run throws for a destroyed stream" (C#
// refuses a stream it can't read or rewind): a stream is read once here, so one that was
// already sent is refused, when it is added and when the turn is run.
#[tokio::test]
async fn a_stream_that_was_already_sent_is_refused() {
    let reuse = "It is forbidden to re-use the same stream for more than one attachment. Use a unique stream per put attachment command.";
    let is_reuse = |error: Error| invalid_operation(error).starts_with(reuse);
    let mut conversation = new_conversation("conversations/att3|");
    let sent_before = StreamBody::from_reader(&b"abc"[..]);
    assert!(sent_before.take().is_some());
    let error = conversation
        .add_attachment("file.png", sent_before, "image/png")
        .unwrap_err();
    assert!(is_reuse(error));

    let stream = StreamBody::from_reader(&b"abc"[..]);
    conversation
        .add_attachment("file.png", stream.clone(), "image/png")
        .unwrap();
    assert!(stream.take().is_some());
    let requests = serve(&mut conversation, Vec::new());
    let error = conversation.run::<Value>().await.unwrap_err();
    assert!(is_reuse(error));
    assert!(sent(&requests).is_empty());
}

// ----- Handlers -----

#[derive(Debug, Deserialize)]
struct ValueArgs {
    value: String,
}

#[derive(Debug, Serialize)]
struct Output {
    result: &'static str,
    data: String,
}

// Port of the Node.js client's AiConversationTest "handle method works without request
// parameter (backward compat, async)" and "(…, sync)", and the Java client's
// AiConversationTests.handleMethod_worksWithoutRequestParameter_backwardCompat_async and
// _sync: the handler's result is the next turn's response.
#[tokio::test]
async fn handle_gets_the_arguments_and_its_result_is_the_response() {
    let mut conversation = new_conversation("conversations/12|");
    let captured = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&captured);
    conversation
        .handle("simple-action", move |args: ValueArgs| {
            seen.lock().unwrap().push(args.value.clone());
            async move {
                tokio::task::yield_now().await;
                Ok::<_, Infallible>(Output {
                    result: "success",
                    data: args.value,
                })
            }
        })
        .unwrap();
    conversation
        .handle("sync-action", |args: Value| {
            ok(json!({ "processed": true, "input": args["input"] }))
        })
        .unwrap();
    let requests = serve(
        &mut conversation,
        vec![
            Reply::Result(actions(
                "conversations/12-A",
                &[
                    ("simple-action", "tool-100", r#"{"value":"test-data"}"#),
                    ("sync-action", "tool-101", r#"{"input":"test"}"#),
                ],
            )),
            Reply::Result(done("conversations/12-A", json!({ "Answer": "ok" }))),
        ],
    );
    conversation.set_user_prompt("go").unwrap();
    let answer = conversation.run::<Value>().await.unwrap();

    assert_eq!(answer.status, AiConversationResult::Done);
    assert_eq!(answer.answer, Some(json!({ "Answer": "ok" })));
    assert_eq!(*captured.lock().unwrap(), vec!["test-data".to_owned()]);
    let requests = sent(&requests);
    assert_eq!(requests.len(), 2);
    let second = &requests[1];
    assert_eq!(second.body["UserPrompt"], json!([]));
    assert_eq!(
        second.query("changeVector").as_deref(),
        Some("A:2-conversations/12-A")
    );
    let responses = second.body["ActionResponses"].as_array().unwrap();
    assert_eq!(responses[0]["ToolId"], "tool-100");
    assert_eq!(
        content_json(&responses[0]),
        json!({ "result": "success", "data": "test-data" })
    );
    assert_eq!(responses[1]["ToolId"], "tool-101");
    assert_eq!(
        content_json(&responses[1]),
        json!({ "processed": true, "input": "test" })
    );
}

// Port of the Node.js client's AiConversationTest "handle method works with request parameter
// (with metadata, async)" and "(…, sync)", and the Java client's
// AiConversationTests.handleMethod_worksWithRequestParameter_withMetadata_async and _sync.
#[tokio::test]
async fn handle_with_request_gets_the_request_too() {
    let mut conversation = new_conversation("conversations/14|");
    let captured = Arc::new(Mutex::new(None));
    let seen = Arc::clone(&captured);
    conversation
        .handle_with_request(
            "action-with-request",
            move |request: AiAgentActionRequest, args: Value| {
                *seen.lock().unwrap() = Some((request.clone(), args.clone()));
                ok(json!({ "toolId": request.tool_id, "data": args["data"] }))
            },
        )
        .unwrap();
    let requests = serve(
        &mut conversation,
        vec![
            Reply::Result(actions(
                "conversations/14-A",
                &[(
                    "action-with-request",
                    "tool-102",
                    r#"{"data":"metadata-test"}"#,
                )],
            )),
            Reply::Result(done("conversations/14-A", json!({}))),
        ],
    );
    conversation.set_user_prompt("go").unwrap();
    conversation.run::<Value>().await.unwrap();

    let (request, args) = captured.lock().unwrap().clone().unwrap();
    assert_eq!(request.name, "action-with-request");
    assert_eq!(request.tool_id, "tool-102");
    assert_eq!(args["data"], "metadata-test");
    let responses = sent(&requests)[1].body["ActionResponses"].clone();
    assert_eq!(
        content_json(&responses[0]),
        json!({ "toolId": "tool-102", "data": "metadata-test" })
    );
}

// Port of the Node.js client's AiConversationTest "handle() and receive() accept handlers for
// no-args action tools" and the Java client's AiConversationTests.handle_noArgsTool_sendsHandlerResult
// and receive_noArgsTool_receivesRequest. The arguments aren't read, so they may be empty.
#[tokio::test]
async fn handlers_and_receivers_without_arguments() {
    let mut conversation = new_conversation("conversations/37|");
    let received = Arc::new(Mutex::new(None));
    let seen = Arc::clone(&received);
    let responder = conversation.responder();
    conversation
        .handle_without_arguments("get-current-time", || ok(json!({ "now": "12:00" })))
        .unwrap();
    conversation
        .receive_without_arguments("ping", move |request: AiAgentActionRequest| {
            let added = responder.add_action_response(&request.tool_id, "pong");
            *seen.lock().unwrap() = Some(request);
            std::future::ready(added)
        })
        .unwrap();
    let requests = serve(
        &mut conversation,
        vec![
            Reply::Result(actions(
                "conversations/37-A",
                &[("get-current-time", "tool-1", "{}"), ("ping", "tool-2", "")],
            )),
            Reply::Result(done("conversations/37-A", json!({}))),
        ],
    );
    conversation.set_user_prompt("go").unwrap();
    let answer = conversation.run::<Value>().await.unwrap();
    assert_eq!(answer.status, AiConversationResult::Done);

    let request = received.lock().unwrap().clone().unwrap();
    assert_eq!(request.tool_id, "tool-2");
    assert_eq!(request.arguments, "");
    let responses = sent(&requests)[1].body["ActionResponses"].clone();
    assert_eq!(
        responses,
        json!([
            { "ToolId": "tool-1", "Content": r#"{"now":"12:00"}"# },
            { "ToolId": "tool-2", "Content": "pong" }
        ])
    );
}

// C#: a `string` result is sent as it is, anything else as JSON; `string` arguments are the
// raw arguments.
#[tokio::test]
async fn string_results_are_sent_as_text_and_string_arguments_are_raw() {
    let mut conversation = new_conversation("conversations/38|");
    conversation
        .handle("echo", |raw: String| ok(format!("raw: {raw}")))
        .unwrap();
    conversation
        .handle_without_arguments("static", || ok("a static str"))
        .unwrap();
    conversation
        .handle_without_arguments("number", || ok(42))
        .unwrap();
    let requests = serve(
        &mut conversation,
        vec![
            Reply::Result(actions(
                "conversations/38-A",
                &[
                    ("echo", "t1", r#"{"a": 1}"#),
                    ("static", "t2", "{}"),
                    ("number", "t3", "{}"),
                ],
            )),
            Reply::Result(done("conversations/38-A", json!({}))),
        ],
    );
    conversation.set_user_prompt("go").unwrap();
    conversation.run::<Value>().await.unwrap();
    assert_eq!(
        sent(&requests)[1].body["ActionResponses"],
        json!([
            { "ToolId": "t1", "Content": r#"raw: {"a": 1}"# },
            { "ToolId": "t2", "Content": "a static str" },
            { "ToolId": "t3", "Content": "42" }
        ])
    );
}

// Port of the Node.js client's AiConversationTest "receive should reject duplicate action
// names" and the Java client's AiConversationTests.receiveShouldRejectDuplicateActionNames.
#[test]
fn an_action_has_one_handler() {
    let mut conversation = new_conversation("conversations/4|");
    conversation
        .receive("do-work", |_, _: Value| ok(()))
        .unwrap();
    let message = invalid_operation(
        conversation
            .receive("do-work", |_, _: Value| ok(()))
            .unwrap_err(),
    );
    assert_eq!(message, "Action 'do-work' already exists.");
    assert!(conversation.handle("do-work", |_: Value| ok("x")).is_err());
    assert!(
        conversation
            .handle_without_arguments("other", || ok("x"))
            .is_ok()
    );
}

/// An error with a source, for the error message the model gets.
#[derive(Debug)]
struct Outer(std::io::Error);

impl fmt::Display for Outer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("could not reach the weather service")
    }
}

impl std::error::Error for Outer {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.0)
    }
}

// Port of the Java client's AiConversationTests.handle_noArgsTool_respectsErrorStrategy, the
// Node.js client's AiConversationTest "receive with RaiseImmediately should bubble errors;
// default should record to model" and the Java client's
// receiveWithRaiseImmediatelyShouldAcceptErrorStrategies: here the handlers fail during a run.
#[tokio::test]
async fn handler_errors_follow_the_error_strategy() {
    // SendErrorsToModel (the default): the error and its sources are the response.
    let mut conversation = new_conversation("conversations/19|");
    conversation
        .handle_without_arguments("fail-send", || {
            std::future::ready(Err::<String, _>(Outer(std::io::Error::other(
                "connection refused",
            ))))
        })
        .unwrap();
    conversation
        .receive("boom-default", |_, _: Value| {
            std::future::ready(Err::<(), _>(std::io::Error::other("failure-default")))
        })
        .unwrap()
        .error_strategy(AiHandleErrorStrategy::SendErrorsToModel);
    let requests = serve(
        &mut conversation,
        vec![
            Reply::Result(actions(
                "conversations/19-A",
                &[
                    ("fail-send", "tool-203", "{}"),
                    ("boom-default", "tool-204", "{}"),
                ],
            )),
            Reply::Result(done("conversations/19-A", json!({}))),
        ],
    );
    conversation.set_user_prompt("go").unwrap();
    let answer = conversation.run::<Value>().await.unwrap();
    assert_eq!(answer.status, AiConversationResult::Done);
    assert_eq!(
        sent(&requests)[1].body["ActionResponses"],
        json!([
            { "ToolId": "tool-203", "Content": "could not reach the weather service\n  connection refused" },
            { "ToolId": "tool-204", "Content": "failure-default" }
        ])
    );
    // Both went with the second turn.
    assert!(conversation.responder.is_empty());

    // RaiseImmediately: the run stops with the handler's error.
    let mut conversation = new_conversation("conversations/20|");
    conversation
        .handle_without_arguments("fail-raise", || {
            std::future::ready(Err::<String, _>(std::io::Error::other("boom-raise")))
        })
        .unwrap()
        .error_strategy(AiHandleErrorStrategy::RaiseImmediately);
    let requests = serve(
        &mut conversation,
        vec![Reply::Result(actions(
            "conversations/20-A",
            &[("fail-raise", "tool-202", "{}")],
        ))],
    );
    conversation.set_user_prompt("go").unwrap();
    let error = conversation.run::<Value>().await.unwrap_err();
    let Error::Callback { message, source } = error else {
        panic!("expected Callback, got {error:?}");
    };
    assert!(message.contains("fail-raise"), "{message}");
    assert!(message.contains("boom-raise"), "{message}");
    assert_eq!(
        source.downcast_ref::<std::io::Error>().unwrap().to_string(),
        "boom-raise"
    );
    assert_eq!(sent(&requests).len(), 1);
}

// C#: a handler's result that can't be a response (null, empty) is handled by the strategy too.
#[tokio::test]
async fn a_result_that_cannot_be_a_response_follows_the_error_strategy() {
    let mut conversation = new_conversation("conversations/21|");
    conversation
        .handle_without_arguments("nothing", || ok(Option::<String>::None))
        .unwrap();
    conversation
        .handle_without_arguments("empty", || ok(String::new()))
        .unwrap();
    let requests = serve(
        &mut conversation,
        vec![
            Reply::Result(actions(
                "conversations/21-A",
                &[("nothing", "t1", "{}"), ("empty", "t2", "{}")],
            )),
            Reply::Result(done("conversations/21-A", json!({}))),
        ],
    );
    conversation.set_user_prompt("go").unwrap();
    conversation.run::<Value>().await.unwrap();
    assert_eq!(
        sent(&requests)[1].body["ActionResponses"],
        json!([
            { "ToolId": "t1", "Content": "Action response for 't1' cannot be null. (Parameter 'actionResponse')" },
            { "ToolId": "t2", "Content": "actionResponse cannot be null or empty" }
        ])
    );

    let mut conversation = new_conversation("conversations/22|");
    conversation
        .handle_without_arguments("nothing", || ok(Option::<String>::None))
        .unwrap()
        .error_strategy(AiHandleErrorStrategy::RaiseImmediately);
    serve(
        &mut conversation,
        vec![Reply::Result(actions(
            "conversations/22-A",
            &[("nothing", "t1", "{}")],
        ))],
    );
    conversation.set_user_prompt("go").unwrap();
    let error = conversation.run::<Value>().await.unwrap_err();
    assert!(invalid_argument(error).contains("cannot be null"));
}

// C# reads the arguments before its error handling: arguments that don't fit stop the run,
// whatever the strategy.
#[tokio::test]
async fn arguments_that_do_not_deserialize_stop_the_run() {
    let mut conversation = new_conversation("conversations/23|");
    conversation
        .handle("typed", |args: ValueArgs| ok(args.value))
        .unwrap();
    serve(
        &mut conversation,
        vec![Reply::Result(actions(
            "conversations/23-A",
            &[("typed", "t1", r#"{"other": 1}"#)],
        ))],
    );
    conversation.set_user_prompt("go").unwrap();
    let error = conversation.run::<Value>().await.unwrap_err();
    let Error::InvalidData { message, .. } = &error else {
        panic!("expected InvalidData, got {error:?}");
    };
    assert!(message.contains("'typed'"), "{message}");
    assert!(message.contains("'t1'"), "{message}");
}

// Port of the Node.js client's AiConversationTest "onUnhandledAction event is called when
// action has no handler" and "onUnhandledAction receives correct event args structure", and
// the Java client's AiConversationTests.onUnhandledAction_eventIsCalled_whenActionHasNoHandler
// and onUnhandledAction_receivesCorrectEventArgsStructure: here a run raises it.
#[tokio::test]
async fn actions_without_a_handler_go_to_on_unhandled_action() {
    let mut conversation = new_conversation("conversations/7|");
    let received = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&received);
    conversation.on_unhandled_action(move |args: UnhandledActionEventArgs| {
        let added = args
            .responder
            .add_action_response(&args.action.tool_id, "handled by the event");
        seen.lock().unwrap().push(args.action);
        std::future::ready(added)
    });
    let requests = serve(
        &mut conversation,
        vec![
            Reply::Result(actions(
                "conversations/7-A",
                &[("custom-action", "tool-789", r#"{"key":"value"}"#)],
            )),
            Reply::Result(done("conversations/7-A", json!({}))),
        ],
    );
    conversation.set_user_prompt("go").unwrap();
    let answer = conversation.run::<Value>().await.unwrap();
    assert_eq!(answer.status, AiConversationResult::Done);

    let received = received.lock().unwrap().clone();
    assert_eq!(received.len(), 1);
    assert_eq!(received[0].name, "custom-action");
    assert_eq!(received[0].tool_id, "tool-789");
    assert_eq!(received[0].arguments, r#"{"key":"value"}"#);
    assert_eq!(
        sent(&requests)[1].body["ActionResponses"],
        json!([{ "ToolId": "tool-789", "Content": "handled by the event" }])
    );

    // An error from the event stops the run.
    let mut conversation = new_conversation("conversations/7b|");
    conversation.on_unhandled_action(|_| {
        std::future::ready(Err::<(), _>(std::io::Error::other("no thanks")))
    });
    serve(
        &mut conversation,
        vec![Reply::Result(actions(
            "conversations/7b-A",
            &[("custom-action", "tool-1", "{}")],
        ))],
    );
    conversation.set_user_prompt("go").unwrap();
    let error = conversation.run::<Value>().await.unwrap_err();
    assert!(
        matches!(&error, Error::Callback { message, .. } if message.contains("no thanks")),
        "{error:?}"
    );
}

// Port of the Node.js client's AiConversationTest "error thrown when action undefined and no
// onUnhandledAction event" and the Java client's
// AiConversationTests.errorThrown_whenActionUndefined_andNoOnUnhandledActionEvent (they only
// check that no event is set; this runs the turn).
#[tokio::test]
async fn an_action_without_a_handler_or_event_stops_the_run() {
    let mut conversation = new_conversation("conversations/8|");
    serve(
        &mut conversation,
        vec![Reply::Result(actions(
            "conversations/8-A",
            &[("unhandled-action", "tool-456", r#"{"test":"data"}"#)],
        ))],
    );
    conversation.set_user_prompt("test prompt").unwrap();
    let message = invalid_operation(conversation.run::<Value>().await.unwrap_err());
    assert!(
        message.starts_with(
            "There is no action defined for action 'unhandled-action' on agent 'agents/1-A' \
             (conversations/8-A), but it was invoked by the model with: {\"test\":\"data\"}."
        ),
        "{message}"
    );
}

// C#: a receiver that doesn't answer ends the run with ActionRequired; it isn't called again in
// that run when the server asks again, and the response added afterwards goes with the next
// run.
#[tokio::test]
async fn receivers_leave_actions_to_answer_after_the_run() {
    let mut conversation = new_conversation("conversations/30|");
    let calls = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&calls);
    conversation
        .handle("lookup", |_: Value| ok("found"))
        .unwrap();
    conversation
        .receive("approve", move |request: AiAgentActionRequest, _: Value| {
            seen.lock().unwrap().push(request.tool_id);
            ok(())
        })
        .unwrap();
    let requests = serve(
        &mut conversation,
        vec![
            Reply::Result(actions(
                "conversations/30-A",
                &[("lookup", "l1", "{}"), ("approve", "a1", "{}")],
            )),
            // The lookup is answered; the approval is still pending.
            Reply::Result(actions("conversations/30-A", &[("approve", "a1", "{}")])),
            Reply::Result(done("conversations/30-A", json!({ "Answer": "approved" }))),
        ],
    );
    conversation.set_user_prompt("buy it").unwrap();
    let answer = conversation.run::<Value>().await.unwrap();
    assert_eq!(answer.status, AiConversationResult::ActionRequired);
    assert_eq!(answer.answer, None);
    assert_eq!(*calls.lock().unwrap(), vec!["a1".to_owned()]);
    let required = conversation.required_actions().unwrap();
    assert_eq!(required.len(), 1);
    assert_eq!(required[0].name, "approve");

    conversation.add_action_response("a1", "yes").unwrap();
    let answer = conversation.run::<Value>().await.unwrap();
    assert_eq!(answer.status, AiConversationResult::Done);
    assert_eq!(answer.answer, Some(json!({ "Answer": "approved" })));

    let requests = sent(&requests);
    assert_eq!(requests.len(), 3);
    assert_eq!(
        requests[1].body["ActionResponses"],
        json!([{ "ToolId": "l1", "Content": "found" }])
    );
    assert_eq!(
        requests[2].body["ActionResponses"],
        json!([{ "ToolId": "a1", "Content": "yes" }])
    );
    assert_eq!(conversation.required_actions().unwrap(), &[]);
}

// ----- Output options -----

#[derive(Debug, Serialize, Deserialize, PartialEq)]
struct Summary {
    summary: String,
    score: i32,
}

fn summary() -> Summary {
    Summary {
        summary: "a short summary".to_owned(),
        score: 5,
    }
}

// Port of the Node.js client's AiConversationTest "run() passes output options through to the
// conversation turn" and "run/stream output options overloads are typed".
#[tokio::test]
async fn runs_send_their_output_options() {
    let mut conversation = new_conversation("conversations/30|");
    let requests = serve(
        &mut conversation,
        vec![
            Reply::Result(done("conversations/30-A", json!({ "Answer": "x" }))),
            Reply::Result(done("conversations/30-A", json!("free text"))),
            Reply::Result(done("conversations/30-A", json!("free text"))),
            Reply::Result(done(
                "conversations/30-A",
                json!({ "summary": "s", "score": 1 }),
            )),
        ],
    );
    conversation.set_user_prompt("1").unwrap();
    let plain = conversation.run::<Value>().await.unwrap();
    conversation.set_user_prompt("2").unwrap();
    let text: AiAnswer<String> = conversation.run::<String>().await.unwrap();
    conversation.set_user_prompt("3").unwrap();
    let no_schema = conversation
        .run_with_schema::<String>(AiOutputOptions::no_schema())
        .await
        .unwrap();
    conversation.set_user_prompt("4").unwrap();
    let typed: AiAnswer<Summary> = conversation.run_with_sample(&summary()).await.unwrap();

    assert_eq!(plain.answer, Some(json!({ "Answer": "x" })));
    assert_eq!(text.answer.as_deref(), Some("free text"));
    assert_eq!(no_schema.answer.as_deref(), Some("free text"));
    assert_eq!(
        typed.answer,
        Some(Summary {
            summary: "s".to_owned(),
            score: 1
        })
    );
    let requests = sent(&requests);
    assert_eq!(requests[0].body.get("OutputOptions"), None);
    assert_eq!(requests[0].query("streaming"), None);
    assert_eq!(
        requests[1].body["OutputOptions"],
        json!({ "NoSchema": true })
    );
    assert_eq!(
        requests[2].body["OutputOptions"],
        json!({ "NoSchema": true })
    );
    assert_eq!(
        requests[3].body["OutputOptions"],
        json!({ "SampleObject": r#"{"summary":"a short summary","score":5}"# })
    );
}

// Port of the Node.js client's AiConversationTest "runWithSchema() accepts a schema string, a
// sample object or output options".
#[tokio::test]
async fn run_with_schema_takes_a_schema_a_sample_or_options() {
    let mut conversation = new_conversation("conversations/32|");
    let replies = (0..4)
        .map(|_| {
            Reply::Result(done(
                "conversations/32-A",
                json!({ "summary": "s", "score": 1 }),
            ))
        })
        .collect();
    let requests = serve(&mut conversation, replies);
    conversation.set_user_prompt("1").unwrap();
    conversation
        .run_with_output_schema::<Summary>(r#"{"type":"object"}"#)
        .await
        .unwrap();
    conversation.set_user_prompt("2").unwrap();
    conversation.run_with_sample(&summary()).await.unwrap();
    conversation.set_user_prompt("3").unwrap();
    conversation
        .run_with_schema::<Value>(
            AiOutputOptions::with_sample_object(&json!({ "summary": "wrapped" })).unwrap(),
        )
        .await
        .unwrap();
    conversation.set_user_prompt("4").unwrap();
    let reply = conversation
        .run_with_schema::<String>(AiOutputOptions::no_schema())
        .await;
    // The scripted answer is an object, which a String answer can't read.
    assert!(matches!(reply, Err(Error::InvalidData { .. })), "{reply:?}");

    let requests = sent(&requests);
    assert_eq!(
        requests[0].body["OutputOptions"],
        json!({ "OutputSchema": r#"{"type":"object"}"# })
    );
    assert_eq!(
        requests[1].body["OutputOptions"],
        json!({ "SampleObject": r#"{"summary":"a short summary","score":5}"# })
    );
    assert_eq!(
        requests[2].body["OutputOptions"],
        json!({ "SampleObject": r#"{"summary":"wrapped"}"# })
    );
    assert_eq!(
        requests[3].body["OutputOptions"],
        json!({ "NoSchema": true })
    );
}

// Port of the Node.js client's AiConversationTest "run() rejects noSchema combined with a schema
// or sample object", with C#'s checks against the answer type.
#[tokio::test]
async fn output_options_must_fit_the_answer_type() {
    let mut conversation = new_conversation("conversations/31|");
    serve(&mut conversation, Vec::new());
    conversation.set_user_prompt("never sent").unwrap();

    let mut schema_and_no_schema = AiOutputOptions::with_output_schema("{}").unwrap();
    schema_and_no_schema.no_schema = true;
    let message = invalid_operation(
        conversation
            .run_with_schema::<Value>(schema_and_no_schema.clone())
            .await
            .unwrap_err(),
    );
    assert!(message.contains("no_schema"), "{message}");
    assert!(message.contains("'Value'"), "{message}");
    let message = invalid_operation(
        conversation
            .run_with_schema::<String>(schema_and_no_schema)
            .await
            .unwrap_err(),
    );
    assert!(message.contains("raw String"), "{message}");

    let mut sample_and_no_schema = AiOutputOptions::with_sample_object(&json!({ "a": 1 })).unwrap();
    sample_and_no_schema.no_schema = true;
    let message = invalid_operation(
        conversation
            .run_with_schema::<Summary>(sample_and_no_schema)
            .await
            .unwrap_err(),
    );
    assert!(message.contains("'Summary'"), "{message}");

    let message = invalid_argument(
        conversation
            .run_with_output_schema::<Value>("   ")
            .await
            .unwrap_err(),
    );
    assert!(message.contains("outputSchema"), "{message}");

    // A String answer can't have a sample object.
    let message = invalid_operation(
        conversation
            .run_with_sample(&"not an object".to_owned())
            .await
            .unwrap_err(),
    );
    assert!(message.contains("raw String"), "{message}");
    // Nor a structured answer no schema.
    let message = invalid_operation(
        conversation
            .run_with_schema::<Value>(AiOutputOptions::no_schema())
            .await
            .unwrap_err(),
    );
    assert!(message.contains("no_schema"), "{message}");
    // Nothing was sent, so the prompt is still there.
    assert_eq!(conversation.prompt_parts.len(), 1);
}

// C# sends empty output options as `{}` (the agent's schema stays); the Node.js client rejects
// them ("runWithSchema() and streamWithSchema() reject an options object with nothing set").
#[tokio::test]
async fn empty_output_options_are_sent_as_they_are() {
    let mut conversation = new_conversation("conversations/34|");
    let requests = serve(
        &mut conversation,
        vec![Reply::Result(done("conversations/34-A", json!({})))],
    );
    conversation.set_user_prompt("go").unwrap();
    conversation
        .run_with_schema::<Value>(AiOutputOptions::new())
        .await
        .unwrap();
    assert_eq!(sent(&requests)[0].body["OutputOptions"], json!({}));
}

// ----- Streaming -----

type Chunks = Arc<Mutex<Vec<String>>>;
type Ready = std::future::Ready<std::result::Result<(), Infallible>>;

/// A chunk callback that records what it gets.
fn recorder() -> (Chunks, impl FnMut(String) -> Ready + Send + 'static) {
    let chunks = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&chunks);
    (chunks, move |chunk: String| {
        seen.lock().unwrap().push(chunk);
        ok(())
    })
}

// Port of the Node.js client's AiConversationTest "stream(callback) streams raw text with an
// empty property path and noSchema".
#[tokio::test]
async fn a_string_answer_streams_whole_without_a_schema() {
    let mut conversation = new_conversation("conversations/33|");
    let requests = serve(
        &mut conversation,
        vec![Reply::Streamed(
            vec!["the whole", " answer"],
            done("conversations/33-A", json!("the whole answer")),
        )],
    );
    let (chunks, on_chunk) = recorder();
    conversation.set_user_prompt("tell me").unwrap();
    let answer = conversation
        .stream::<String, _, _, _>("", on_chunk)
        .await
        .unwrap();
    assert_eq!(answer.answer.as_deref(), Some("the whole answer"));
    assert_eq!(*chunks.lock().unwrap(), vec!["the whole", " answer"]);
    let request = &sent(&requests)[0];
    assert_eq!(request.query("streaming").as_deref(), Some("true"));
    assert_eq!(request.query("streamPropertyPath").as_deref(), Some(""));
    assert_eq!(request.body["OutputOptions"], json!({ "NoSchema": true }));
}

// Port of the Node.js client's AiConversationTest "stream() requires a property path unless
// noSchema is set".
#[tokio::test]
async fn a_stream_needs_a_property_path_unless_there_is_no_schema() {
    let mut conversation = new_conversation("conversations/34|");
    let requests = serve(
        &mut conversation,
        vec![
            Reply::Streamed(vec!["x"], done("conversations/34-A", json!("x"))),
            Reply::Streamed(
                vec!["s"],
                done("conversations/34-A", json!({ "summary": "s", "score": 1 })),
            ),
        ],
    );
    conversation.set_user_prompt("go").unwrap();
    for path in ["", "  "] {
        let error = conversation
            .stream::<Value, _, _, _>(path, |_: String| ok(()))
            .await
            .unwrap_err();
        assert_eq!(
            invalid_argument(error),
            "streamPropertyPath cannot be empty"
        );
    }
    let error = conversation
        .stream_with_schema::<Value, _, _, _>(
            "",
            AiOutputOptions::with_output_schema("{}").unwrap(),
            |_: String| ok(()),
        )
        .await
        .unwrap_err();
    assert_eq!(
        invalid_argument(error),
        "streamPropertyPath cannot be empty"
    );

    conversation
        .stream_with_schema::<String, _, _, _>("", AiOutputOptions::no_schema(), |_: String| ok(()))
        .await
        .unwrap();
    conversation.set_user_prompt("again").unwrap();
    conversation
        .stream_with_schema::<Summary, _, _, _>(
            FieldPath::from("summary"),
            AiOutputOptions::with_output_schema(r#"{"type":"object"}"#).unwrap(),
            |_: String| ok(()),
        )
        .await
        .unwrap();

    let requests = sent(&requests);
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0].query("streamPropertyPath").as_deref(), Some(""));
    assert_eq!(
        requests[0].body["OutputOptions"],
        json!({ "NoSchema": true })
    );
    assert_eq!(
        requests[1].query("streamPropertyPath").as_deref(),
        Some("summary")
    );
    assert_eq!(
        requests[1].body["OutputOptions"],
        json!({ "OutputSchema": r#"{"type":"object"}"# })
    );
}

// Port of the Node.js client's AiConversationTest "streamWithSchema() accepts a schema string, a
// sample object or output options".
#[tokio::test]
async fn stream_with_schema_takes_a_sample_or_options() {
    let mut conversation = new_conversation("conversations/35|");
    let result = || {
        done(
            "conversations/35-A",
            json!({ "summary": "a b", "score": 2 }),
        )
    };
    let requests = serve(
        &mut conversation,
        vec![
            Reply::Streamed(vec!["a", " b"], result()),
            Reply::Streamed(vec!["a b"], result()),
        ],
    );
    let (chunks, on_chunk) = recorder();
    conversation.set_user_prompt("1").unwrap();
    let answer = conversation
        .stream_with_sample("summary", &summary(), on_chunk)
        .await
        .unwrap();
    assert_eq!(answer.answer.unwrap().summary, "a b");
    assert_eq!(*chunks.lock().unwrap(), vec!["a", " b"]);
    conversation.set_user_prompt("2").unwrap();
    conversation
        .stream_with_schema::<Summary, _, _, _>(
            "summary",
            AiOutputOptions::with_sample_object(&json!({ "summary": "wrapped" })).unwrap(),
            |_: String| ok(()),
        )
        .await
        .unwrap();

    let requests = sent(&requests);
    assert!(
        requests
            .iter()
            .all(|r| r.query("streamPropertyPath").as_deref() == Some("summary"))
    );
    assert_eq!(
        requests[0].body["OutputOptions"],
        json!({ "SampleObject": r#"{"summary":"a short summary","score":5}"# })
    );
    assert_eq!(
        requests[1].body["OutputOptions"],
        json!({ "SampleObject": r#"{"summary":"wrapped"}"# })
    );
}

// C#: the callback gets the chunks of every turn of the run (each turn streams), and the
// handlers run between them.
#[tokio::test]
async fn a_streamed_run_streams_every_turn() {
    let mut conversation = new_conversation("conversations/40|");
    conversation
        .handle_without_arguments("lookup", || ok("found"))
        .unwrap();
    let requests = serve(
        &mut conversation,
        vec![
            Reply::Streamed(
                vec!["Let me check"],
                actions("conversations/40-A", &[("lookup", "t1", "{}")]),
            ),
            Reply::Streamed(
                vec!["It is", " found"],
                done("conversations/40-A", json!({ "Answer": "It is found" })),
            ),
        ],
    );
    let (chunks, on_chunk) = recorder();
    conversation.set_user_prompt("where is it?").unwrap();
    let answer = conversation
        .stream::<Value, _, _, _>("Answer", on_chunk)
        .await
        .unwrap();
    assert_eq!(answer.answer, Some(json!({ "Answer": "It is found" })));
    assert_eq!(
        *chunks.lock().unwrap(),
        vec!["Let me check", "It is", " found"]
    );
    let requests = sent(&requests);
    assert_eq!(requests.len(), 2);
    assert!(
        requests
            .iter()
            .all(|r| r.query("streamPropertyPath").as_deref() == Some("Answer"))
    );
    assert_eq!(
        requests[1].body["ActionResponses"],
        json!([{ "ToolId": "t1", "Content": "found" }])
    );
}

#[tokio::test]
async fn a_failing_chunk_callback_stops_the_run() {
    let mut conversation = new_conversation("conversations/41|");
    serve(
        &mut conversation,
        vec![Reply::Streamed(
            vec!["a", "b"],
            done("conversations/41-A", json!({ "Answer": "ab" })),
        )],
    );
    conversation.set_user_prompt("go").unwrap();
    let error = conversation
        .stream::<Value, _, _, _>("Answer", |_: String| {
            std::future::ready(Err(std::io::Error::other("the screen is gone")))
        })
        .await
        .unwrap_err();
    assert!(
        matches!(&error, Error::Callback { message, .. } if message.contains("the screen is gone")),
        "{error:?}"
    );
}

// C#'s streams don't forget the tool calls handled before (only runs do): a tool call a run
// already handled isn't handled again by a stream.
#[tokio::test]
async fn streams_keep_the_tool_calls_already_handled() {
    let mut conversation = new_conversation("conversations/42|");
    let calls = Arc::new(Mutex::new(0));
    let counted = Arc::clone(&calls);
    conversation
        .receive("approve", move |_, _: Value| {
            *counted.lock().unwrap() += 1;
            ok(())
        })
        .unwrap();
    serve(
        &mut conversation,
        vec![
            Reply::Result(actions("conversations/42-A", &[("approve", "a1", "{}")])),
            Reply::Streamed(
                vec![],
                actions("conversations/42-A", &[("approve", "a1", "{}")]),
            ),
            Reply::Result(actions("conversations/42-A", &[("approve", "a1", "{}")])),
        ],
    );
    conversation.set_user_prompt("1").unwrap();
    conversation.run::<Value>().await.unwrap();
    conversation.set_user_prompt("2").unwrap();
    let answer = conversation
        .stream::<Value, _, _, _>("Answer", |_: String| ok(()))
        .await
        .unwrap();
    assert_eq!(answer.status, AiConversationResult::ActionRequired);
    assert_eq!(*calls.lock().unwrap(), 1);
    // A run starts over.
    conversation.set_user_prompt("3").unwrap();
    conversation.run::<Value>().await.unwrap();
    assert_eq!(*calls.lock().unwrap(), 2);
}

// ----- Helpers -----

#[test]
fn error_messages_for_the_model_list_the_sources() {
    let error = Outer(std::io::Error::other("connection refused"));
    assert_eq!(
        error_message_for_llm(&error),
        "could not reach the weather service\n  connection refused"
    );
    let error = Error::invalid_operation("plain");
    assert_eq!(error_message_for_llm(&error), "plain");
}

#[test]
fn short_type_names() {
    assert_eq!(short_type_name::<Summary>(), "Summary");
    assert_eq!(short_type_name::<Value>(), "Value");
    assert!(short_type_name::<Vec<Summary>>().contains("Vec<"));
}
