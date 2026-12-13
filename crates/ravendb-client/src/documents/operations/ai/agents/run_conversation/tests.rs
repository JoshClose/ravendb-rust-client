//! Tests of `RunConversationOperation`: the request it builds and the responses it reads,
//! streamed or not.
//!
//! The expected requests and responses follow C#'s `RunConversationOperation`,
//! `ConversionRequestBody` and `ConversationResult.Convert`; real 7.2.11 traffic is checked in
//! `tests/ai_conversation_fixtures.rs`, which reads `tests/fixtures/ai_conversations/`. Here,
//! a recorded stream is copied in where only the internal reader can split it. Tests ported
//! from the MIT Node.js and Java clients name their source.

use super::*;
use crate::documents::ai::{AiConversationParameterOptions, TextPart};
use crate::documents::commands::batches::test_multipart::{boundary_of, sent_body, sent_parts};
use crate::documents::commands::batches::{
    CopyAttachmentCommandData, PutAttachmentCommandData, multipart,
};
use crate::documents::operations::ai::agents::AiAgentActionRequestType;
use crate::http::{HttpCompressionAlgorithm, StreamBody};
use futures_util::stream;
use http::HeaderMap;
use std::convert::Infallible;
use std::time::Duration;

fn node() -> ServerNode {
    ServerNode::new("http://127.0.0.1:8080", "db")
}

fn conventions() -> DocumentConventions {
    DocumentConventions::default()
}

fn command<T: DeserializeOwned + Send + 'static>(
    operation: &RunConversationOperation<T>,
) -> RunConversationCommand<T> {
    operation.get_command(&conventions()).unwrap()
}

fn request<T: DeserializeOwned + Send + 'static>(
    operation: &RunConversationOperation<T>,
) -> RavenRequest {
    command(operation).create_request(&node()).unwrap()
}

/// Conventions that leave the JSON parts of a multipart turn plain.
fn uncompressed() -> DocumentConventions {
    DocumentConventions::builder()
        .use_http_compression(false)
        .build()
        .unwrap()
}

fn json_body(request: &RavenRequest) -> &str {
    match &request.body {
        Some(RequestBody::Json(bytes)) => std::str::from_utf8(bytes).unwrap(),
        other => panic!("expected a JSON body, got {other:?}"),
    }
}

/// The chunks a [`recorder`] callback got.
type Chunks = Arc<Mutex<Vec<String>>>;

/// What a [`recorder`] callback returns.
type Recorded = std::future::Ready<std::result::Result<(), Infallible>>;

/// A callback that records the chunks it gets.
fn recorder() -> (Chunks, impl FnMut(String) -> Recorded + Send + 'static) {
    let chunks = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&chunks);
    (chunks, move |chunk: String| {
        seen.lock().unwrap().push(chunk);
        std::future::ready(Ok(()))
    })
}

fn recorded(chunks: &Arc<Mutex<Vec<String>>>) -> Vec<String> {
    chunks.lock().unwrap().clone()
}

fn ok_response(body: impl Into<Bytes>) -> RavenResponse {
    RavenResponse::from_bytes(
        "http://127.0.0.1:8080/databases/db/ai/agent",
        StatusCode::OK,
        HeaderMap::new(),
        body,
    )
}

/// Runs the command's response handling as the request executor does.
async fn process<T: DeserializeOwned + Send + 'static>(
    command: &mut RunConversationCommand<T>,
    response: RavenResponse,
) -> Result<()> {
    let cache = HttpCache::new(1024);
    let url = response.url().to_owned();
    command
        .process_response(&cache, response, &url)
        .await
        .map(drop)
}

#[derive(Debug, PartialEq, Deserialize)]
struct Message {
    message: String,
}

// ----- Building the operation -----

#[test]
fn the_agent_and_conversation_ids_are_required() {
    let error = RunConversationOperation::<Value>::new("", "chats/").unwrap_err();
    assert!(
        matches!(&error, Error::InvalidArgument { message } if message == "agentId cannot be null or empty")
    );
    let error = RunConversationOperation::<Value>::new("agents/1-A", "").unwrap_err();
    assert!(
        matches!(&error, Error::InvalidArgument { message } if message == "conversationId cannot be null or empty")
    );
}

// ----- The request -----

#[test]
fn a_minimal_turn_posts_the_defaults() {
    let operation = RunConversationOperation::<Value>::new("support", "chats/1-A")
        .unwrap()
        .user_prompt(["Test prompt"]);
    let request = request(&operation);
    assert_eq!(request.method, http::Method::POST);
    assert_eq!(
        request.url,
        "http://127.0.0.1:8080/databases/db/ai/agent?conversationId=chats%2F1-A&agentId=support&cancelPendingActionTools=False"
    );
    assert!(request.headers.is_empty());
    // C#'s ConversionRequestBody.ToJson: empty lists are sent as arrays, the creation options
    // always (their defaults when none were given), the output options only when set.
    assert_eq!(
        json_body(&request),
        r#"{"ActionResponses":[],"ArtificialActions":[],"CreationOptions":{"ExpirationInSec":null,"MaxModelIterationsPerCall":null,"Parameters":null},"UserPrompt":[{"type":"text","text":"Test prompt"}]}"#
    );
    assert_eq!(command(&operation).response_type(), ResponseType::Object);
    assert!(!command(&operation).is_read_request());
}

#[test]
fn every_option_reaches_the_url_and_the_body() {
    let (_, on_chunk) = recorder();
    let options = AiConversationCreationOptions::new()
        .add_parameter("company", "companies/1-A")
        .unwrap()
        .add_parameter_with_options(
            "ssn",
            "123-45-6789",
            AiConversationParameterOptions::new().send_to_model(false),
        )
        .unwrap()
        .expiration_in_sec(60)
        .max_model_iterations_per_call(3);
    let operation = RunConversationOperation::<String>::new("agents/1-A", "conv/1|")
        .unwrap()
        .user_prompt([ContentPart::text("first"), TextPart::new("second").into()])
        .action_responses([AiAgentActionResponse::new("call_1", "42")])
        .artificial_actions([AiAgentArtificialActionResponse::new("prefs", r#"{"a":1}"#)])
        .creation_options(options)
        .change_vector("A:1-xyz")
        .output_options(AiOutputOptions::no_schema())
        .debug(true)
        .cancel_pending_action_tools(true)
        .stream("Answer.Text", on_chunk);
    let request = request(&operation);
    assert_eq!(
        request.url,
        "http://127.0.0.1:8080/databases/db/ai/agent?conversationId=conv%2F1%7C&agentId=agents%2F1-A&changeVector=A%3A1-xyz&streaming=true&streamPropertyPath=Answer.Text&debug=True&cancelPendingActionTools=True"
    );
    assert_eq!(
        json_body(&request),
        concat!(
            r#"{"ActionResponses":[{"ToolId":"call_1","Content":"42"}],"#,
            r#""ArtificialActions":[{"ToolId":"prefs","Content":"{\"a\":1}"}],"#,
            r#""CreationOptions":{"ExpirationInSec":60,"MaxModelIterationsPerCall":3,"Parameters":{"company":{"Value":"companies/1-A","SendToModel":true},"ssn":{"Value":"123-45-6789","SendToModel":false}}},"#,
            r#""UserPrompt":[{"type":"text","text":"first"},{"type":"text","text":"second"}],"#,
            r#""OutputOptions":{"NoSchema":true}}"#
        )
    );
    assert_eq!(command(&operation).response_type(), ResponseType::Raw);
}

#[test]
fn debug_false_is_sent_when_set() {
    let operation = RunConversationOperation::<Value>::new("a", "c/1")
        .unwrap()
        .debug(false);
    assert!(
        request(&operation)
            .url
            .ends_with("&debug=False&cancelPendingActionTools=False")
    );
}

// Port of the Node.js client's AiStreamingTest "should enable streaming with an empty property
// path for raw text answers" and "should not enable streaming without a property path".
#[test]
fn streaming_is_enabled_by_a_property_path_even_an_empty_one() {
    let (_, on_chunk) = recorder();
    let streamed = RunConversationOperation::<String>::new("agents/1-A", "conv/4|")
        .unwrap()
        .output_options(AiOutputOptions::no_schema())
        .stream("", on_chunk);
    assert!(
        request(&streamed)
            .url
            .contains("&streaming=true&streamPropertyPath=&cancelPendingActionTools=False")
    );

    let not_streamed = RunConversationOperation::<String>::new("agents/1-A", "conv/4|").unwrap();
    let url = request(&not_streamed).url;
    assert!(!url.contains("streaming"));
    assert!(!url.contains("streamPropertyPath"));
}

// Port of the Java client's AiOutputOptionsTest.outputOptionsAreOmittedWhenNotSet and the
// Node.js client's AiStreamingTest "should not send OutputOptions when none are given".
#[test]
fn output_options_are_left_out_when_not_set() {
    let operation = RunConversationOperation::<Value>::new("agents/1-A", "chats/1")
        .unwrap()
        .user_prompt(["hello"]);
    let body: Value = serde_json::from_str(json_body(&request(&operation))).unwrap();
    assert!(body.get("OutputOptions").is_none());
}

// Port of the Java client's AiOutputOptionsTest.sampleObjectIsSentAsJsonString,
// outputSchemaIsSent and noSchemaIsSent, through the request body (and the Node.js client's
// AiStreamingTest cases of the same names). C# sends `{}` for empty options, where the Node.js
// client leaves them out.
#[test]
fn output_options_are_sent_as_csharp_writes_them() {
    #[derive(Serialize)]
    struct AlternativeSchema {
        summary: &'static str,
        score: i32,
    }
    let body = |options: AiOutputOptions| -> Value {
        let operation = RunConversationOperation::<Value>::new("agents/1-A", "chats/1")
            .unwrap()
            .user_prompt(["hello"])
            .creation_options(AiConversationCreationOptions::new())
            .output_options(options);
        serde_json::from_str(json_body(&request(&operation))).unwrap()
    };

    let sample = body(
        AiOutputOptions::with_sample_object(&AlternativeSchema {
            summary: "a short summary",
            score: 5,
        })
        .unwrap(),
    );
    let output = &sample["OutputOptions"];
    let sample_object: Value =
        serde_json::from_str(output["SampleObject"].as_str().unwrap()).unwrap();
    assert_eq!(sample_object["summary"], "a short summary");
    assert_eq!(sample_object["score"], 5);
    assert!(output.get("OutputSchema").is_none());
    assert!(output.get("NoSchema").is_none());

    let schema = r#"{"name":"alt_output","strict":true}"#;
    let with_schema = body(AiOutputOptions::with_output_schema(schema).unwrap());
    assert_eq!(with_schema["OutputOptions"]["OutputSchema"], schema);
    assert!(with_schema["OutputOptions"].get("SampleObject").is_none());

    let no_schema = body(AiOutputOptions::no_schema());
    assert_eq!(
        no_schema["OutputOptions"],
        serde_json::json!({"NoSchema": true})
    );

    assert_eq!(
        body(AiOutputOptions::new())["OutputOptions"],
        serde_json::json!({})
    );
}

#[test]
fn a_new_conversation_ending_with_a_pipe_gets_a_raft_request_id() {
    let operation = RunConversationOperation::<Value>::new("agents/1-A", "chats|").unwrap();
    let first = command(&operation);
    let id = first.raft_unique_request_id().unwrap();
    assert_eq!(id.len(), 36);
    // Each command gets its own id, as C# makes one per command.
    assert_ne!(command(&operation).raft_unique_request_id().unwrap(), id);

    // Other ids still send an (empty) raft-request-id, as C#'s IRaftCommand does.
    for conversation_id in ["chats/", "chats/1-A"] {
        let operation =
            RunConversationOperation::<Value>::new("agents/1-A", conversation_id).unwrap();
        assert_eq!(command(&operation).raft_unique_request_id(), Some(""));
    }
}

/// A turn with two puts (the second one from a stream) and a copy between them.
fn turn_with_attachments() -> RunConversationOperation<Value> {
    let commands: Vec<Box<dyn CommandData>> = vec![
        Box::new(
            PutAttachmentCommandData::new(
                "__this__",
                "photo.png",
                vec![1u8, 2, 3],
                Some("image/png"),
                None,
            )
            .unwrap(),
        ),
        Box::new(
            CopyAttachmentCommandData::new(
                "orders/1-A",
                "invoice.pdf",
                "__this__",
                "invoice.pdf",
                None,
            )
            .unwrap(),
        ),
        Box::new(
            PutAttachmentCommandData::new(
                "__this__",
                "notes.txt",
                StreamBody::new(stream::iter([
                    Ok(Bytes::from_static(b"hel")),
                    Ok(Bytes::new()),
                    Ok(Bytes::from_static(b"lo")),
                ])),
                Some("text/plain"),
                None,
            )
            .unwrap(),
        ),
    ];
    RunConversationOperation::<Value>::new("agents/1-A", "chats/1-A")
        .unwrap()
        .user_prompt(["What is in these files?"])
        .attachment_commands(commands)
}

const TURN_JSON: &str = r#"{"ActionResponses":[],"ArtificialActions":[],"CreationOptions":{"ExpirationInSec":null,"MaxModelIterationsPerCall":null,"Parameters":null},"UserPrompt":[{"type":"text","text":"What is in these files?"}]}"#;

const COMMANDS_JSON: &str = concat!(
    r#"{"Commands":[{"Id":"__this__","Name":"photo.png","ContentType":"image/png","ChangeVector":null,"Type":"AttachmentPUT","FromEtl":false,"RemoteParameters":null,"Hash":null},"#,
    r#"{"Id":"orders/1-A","Name":"invoice.pdf","DestinationId":"__this__","DestinationName":"invoice.pdf","ChangeVector":null,"Type":"AttachmentCOPY"},"#,
    r#"{"Id":"__this__","Name":"notes.txt","ContentType":"text/plain","ChangeVector":null,"Type":"AttachmentPUT","FromEtl":false,"RemoteParameters":null,"Hash":null}]}"#,
);

#[test]
fn attachments_make_a_multipart_request() {
    let operation = turn_with_attachments();
    let command = operation.get_command(&uncompressed()).unwrap();
    let request = command.create_request(&node()).unwrap();
    assert_eq!(request.method, http::Method::POST);
    assert_eq!(
        request.url,
        "http://127.0.0.1:8080/databases/db/ai/agent?conversationId=chats%2F1-A&agentId=agents%2F1-A&cancelPendingActionTools=False"
    );
    // The request itself isn't compressed, and has no length: it is sent in chunks.
    assert_eq!(request.headers.len(), 1);
    let boundary = boundary_of(&request);
    let body = sent_body(&request);
    // The turn's JSON, then the commands, then each attachment's content in order.
    let expected = [
        "--BOUNDARY\r\n\r\n",
        TURN_JSON,
        "\r\n--BOUNDARY\r\n\r\n",
        COMMANDS_JSON,
        "\r\n--BOUNDARY\r\nCommand-Type: AttachmentStream\r\n\r\n\u{1}\u{2}\u{3}",
        "\r\n--BOUNDARY\r\nCommand-Type: AttachmentStream\r\n\r\nhello",
        "\r\n--BOUNDARY--\r\n",
    ]
    .concat();
    assert_eq!(
        String::from_utf8(body.clone())
            .unwrap()
            .replace(&boundary, "BOUNDARY"),
        expected
    );
    assert_eq!(
        body,
        multipart(
            &[TURN_JSON.as_bytes(), COMMANDS_JSON.as_bytes()],
            &[
                &Bytes::from_static(&[1, 2, 3]),
                &Bytes::from_static(b"hello")
            ],
            &boundary
        )
    );
}

// C# writes the turn's JSON and the commands with `BlittableJsonContent` and the conventions:
// in a multipart body each is compressed on its own and names its encoding.
#[test]
fn the_json_parts_are_compressed_as_the_conventions_say() {
    let gzip = DocumentConventions::builder()
        .http_compression_algorithm(HttpCompressionAlgorithm::Gzip)
        .build()
        .unwrap();
    // Zstd is the default.
    for (conventions, encoding) in [(gzip, "gzip"), (DocumentConventions::default(), "zstd")] {
        let command = turn_with_attachments().get_command(&conventions).unwrap();
        let request = command.create_request(&node()).unwrap();
        // Only the JSON parts are compressed, so only they say so.
        assert_eq!(request.headers.len(), 1, "{encoding}");
        let parts = sent_parts(&request);
        assert_eq!(parts.len(), 4, "{encoding}");
        for (part, json) in parts[..2].iter().zip([TURN_JSON, COMMANDS_JSON]) {
            assert_eq!(part.headers, [format!("Content-Encoding: {encoding}")]);
            let magic: &[u8] = if encoding == "gzip" {
                &[0x1f, 0x8b]
            } else {
                &[0x28, 0xb5, 0x2f, 0xfd]
            };
            assert!(part.content.starts_with(magic), "{encoding}");
            assert_eq!(String::from_utf8(part.plain()).unwrap(), json, "{encoding}");
        }
        // The attachments are sent as they are.
        for (part, content) in parts[2..].iter().zip([&[1u8, 2, 3][..], b"hello"]) {
            assert_eq!(part.headers, ["Command-Type: AttachmentStream"]);
            assert_eq!(part.content, content, "{encoding}");
        }
    }
}

#[test]
fn an_empty_attachment_list_is_still_multipart() {
    // C# switches to multipart whenever the list isn't null; its conversation always passes
    // one.
    let operation = RunConversationOperation::<Value>::new("agents/1-A", "chats/1-A")
        .unwrap()
        .attachment_commands(Vec::new());
    let command = operation.get_command(&uncompressed()).unwrap();
    let request = command.create_request(&node()).unwrap();
    let boundary = boundary_of(&request);
    assert!(
        String::from_utf8(sent_body(&request))
            .unwrap()
            .replace(&boundary, "BOUNDARY")
            .ends_with("}\r\n--BOUNDARY\r\n\r\n{\"Commands\":[]}\r\n--BOUNDARY--\r\n")
    );
    // Without streams the turn can be sent again, to another node.
    let again = command.create_request(&node()).unwrap();
    assert_eq!(sent_parts(&again).len(), 2);
}

fn put(name: &str, content: impl Into<AttachmentContent>) -> Box<dyn CommandData> {
    Box::new(PutAttachmentCommandData::new("__this__", name, content, None, None).unwrap())
}

fn stream_reuse(error: &Error) -> bool {
    matches!(error, Error::InvalidOperation { message }
        if message.starts_with("It is forbidden to re-use the same stream for more than one attachment."))
}

// C#'s command constructor: PutAttachmentCommandHelper.ThrowStreamWasAlreadyUsed for a stream
// given to two puts. A stream that a request already took can't be read again (C# rewinds).
#[test]
fn each_put_needs_its_own_unread_stream() {
    let shared = StreamBody::from_reader(&b"abc"[..]);
    let operation = RunConversationOperation::<Value>::new("agents/1-A", "chats/1-A")
        .unwrap()
        .attachment_commands(vec![put("a.txt", shared.clone()), put("b.txt", shared)]);
    let error = operation.get_command(&conventions()).unwrap_err();
    assert!(stream_reuse(&error), "{error:?}");

    let body = StreamBody::from_reader(&b"abc"[..]);
    let operation = RunConversationOperation::<Value>::new("agents/1-A", "chats/1-A")
        .unwrap()
        .attachment_commands(vec![put("a.txt", body.clone())]);
    // Taken by another request after the put was made.
    assert!(body.take().is_some());
    let error = operation.get_command(&conventions()).unwrap_err();
    assert!(stream_reuse(&error), "{error:?}");
}

#[test]
fn a_turn_is_sent_again_until_a_stream_was_read() {
    let operation = RunConversationOperation::<Value>::new("agents/1-A", "chats/1-A")
        .unwrap()
        .attachment_commands(vec![
            put("a.bin", vec![7u8; 4]),
            put("b.txt", StreamBody::from_reader(&b"hello"[..])),
        ]);
    let command = command(&operation);
    // A request that fails before its body is read (the node is down) leaves the stream.
    let unsent = command.create_request(&node()).unwrap();
    drop(unsent);
    let request = command.create_request(&node()).unwrap();
    let parts = sent_parts(&request);
    assert_eq!(parts[2].content, [7u8; 4]);
    assert_eq!(parts[3].content, b"hello");
    // Once it was read, the turn can't be built again.
    let error = command.create_request(&node()).unwrap_err();
    assert!(stream_reuse(&error), "{error:?}");
}

#[tokio::test]
async fn a_failing_stream_ends_the_body_and_the_next_attempt_says_why() {
    let failing = StreamBody::new(stream::iter([
        Ok(Bytes::from_static(b"par")),
        Err(std::io::Error::other("the disk is gone")),
    ]));
    let operation = RunConversationOperation::<Value>::new("agents/1-A", "chats/1-A")
        .unwrap()
        .attachment_commands(vec![put("a.txt", failing)]);
    let command = command(&operation);
    let request = command.create_request(&node()).unwrap();
    let Some(RequestBody::Stream(body)) = &request.body else {
        panic!("a streamed body");
    };
    let mut chunks = body.take().unwrap();
    let mut failed = None;
    while let Some(chunk) = chunks.next().await {
        if let Err(error) = chunk {
            failed = Some(error.to_string());
        }
    }
    assert_eq!(failed.as_deref(), Some("the disk is gone"));
    let error = command.create_request(&node()).unwrap_err();
    assert_eq!(
        error.to_string(),
        "The conversation turn can't be sent again: reading the stream of one of its attachments failed while the conversation turn was sent (the disk is gone), and a stream is read only once."
    );
}

// C#: PutAttachmentCommandHelper.TryValidateStream returns false for content that is already
// in remote storage, so the turn has no part for it.
#[test]
fn content_in_remote_storage_has_no_part() {
    use crate::documents::attachments::RemoteAttachmentFlags;
    use crate::documents::operations::attachments::RemoteAttachmentParameters;
    use chrono::{TimeZone, Utc};

    let at = Utc.with_ymd_and_hms(2025, 1, 2, 3, 4, 5).unwrap();
    let mut remote = RemoteAttachmentParameters::new("my-s3", at).unwrap();
    remote.flags = RemoteAttachmentFlags::Remote;
    let stream = StreamBody::from_reader(&b"abc"[..]);
    let in_remote_storage =
        PutAttachmentCommandData::new("__this__", "archived.pdf", stream.clone(), None, None)
            .unwrap()
            .with_remote_parameters(remote);
    let operation = RunConversationOperation::<Value>::new("agents/1-A", "chats/1-A")
        .unwrap()
        .attachment_commands(vec![Box::new(in_remote_storage), put("b.txt", "hello")]);
    let command = operation.get_command(&uncompressed()).unwrap();
    let parts = sent_parts(&command.create_request(&node()).unwrap());
    assert_eq!(parts.len(), 3);
    let commands = parts[1].json();
    assert_eq!(
        commands["Commands"][0]["RemoteParameters"]["Flags"],
        "Remote"
    );
    assert_eq!(parts[2].content, b"hello");
    assert!(!stream.is_consumed());
}

// ----- A response that isn't streamed -----

#[tokio::test]
async fn reads_the_result_of_a_turn_that_is_not_streamed() {
    let operation = RunConversationOperation::<Message>::new("agents/1-A", "conv/2|").unwrap();
    let mut command = command(&operation);
    process(
        &mut command,
        ok_response(
            r#"{"ConversationId":"conv/2-A","ChangeVector":"A:2-xyz","Response":{"message":"Direct"},"Usage":{"TotalTokens":9},"Elapsed":"00:00:00.5000000","ActionRequests":[]}"#,
        ),
    )
    .await
    .unwrap();
    let result = command.into_result();
    assert_eq!(result.conversation_id.as_deref(), Some("conv/2-A"));
    assert_eq!(result.change_vector.as_deref(), Some("A:2-xyz"));
    assert_eq!(result.response.unwrap().message, "Direct");
    assert_eq!(result.usage.unwrap().total_tokens, 9);
    assert_eq!(result.elapsed, Duration::from_millis(500));
}

#[tokio::test]
async fn a_turn_without_a_body_is_invalid() {
    let operation = RunConversationOperation::<Value>::new("agents/1-A", "chats/1").unwrap();
    for response in [
        ok_response(""),
        RavenResponse::from_bytes("u", StatusCode::NO_CONTENT, HeaderMap::new(), ""),
    ] {
        let mut command = command(&operation);
        let error = process(&mut command, response).await.unwrap_err();
        assert!(
            matches!(&error, Error::InvalidData { message, .. } if message == "Response is invalid.")
        );
    }
}

// ----- Streamed responses -----

// Port of the Node.js client's AiStreamingTest "should parse streaming response correctly"
// and the Java client's AiStreamingTests.shouldParseStreamingResponseCorrectly (with the
// server's PascalCase names).
#[tokio::test]
async fn reads_streamed_chunks_then_the_result() {
    let (chunks, on_chunk) = recorder();
    let operation = RunConversationOperation::<Message>::new("agents/1-A", "conv/1|")
        .unwrap()
        .user_prompt(["Test prompt"])
        .stream("message", on_chunk);
    let mut command = command(&operation);
    process(
        &mut command,
        ok_response(
            "\"Hello\"\n\"World\"\n\"!\"\n{\"ConversationId\":\"conv/1-A\",\"Response\":{\"message\":\"Hello World!\"},\"ChangeVector\":\"A:1-xyz\",\"ActionRequests\":[]}\n",
        ),
    )
    .await
    .unwrap();
    assert_eq!(recorded(&chunks), ["Hello", "World", "!"]);
    let result = command.into_result();
    assert_eq!(result.conversation_id.as_deref(), Some("conv/1-A"));
    assert_eq!(result.response.unwrap().message, "Hello World!");
}

// Port of the Node.js client's AiStreamingTest "should handle non-streaming response
// correctly" and the Java client's AiStreamingTests.shouldHandleNonStreamingResponseCorrectly:
// a streamed turn whose body is only the result.
#[tokio::test]
async fn a_streamed_turn_may_have_only_the_result() {
    let (chunks, on_chunk) = recorder();
    let operation = RunConversationOperation::<Message>::new("agents/1-A", "conv/2|")
        .unwrap()
        .stream("message", on_chunk);
    let mut command = command(&operation);
    process(
        &mut command,
        ok_response(r#"{"ConversationId":"conv/2-A","Response":{"message":"Direct"},"ChangeVector":"A:2-xyz","ActionRequests":[]}"#),
    )
    .await
    .unwrap();
    assert!(recorded(&chunks).is_empty());
    assert_eq!(command.into_result().response.unwrap().message, "Direct");
}

// Port of the Node.js client's AiStreamingTest "should handle empty lines in streaming
// response" and the Java client's AiStreamingTests.shouldHandleEmptyLinesInStreamingResponse.
#[tokio::test]
async fn blank_lines_are_skipped() {
    let (chunks, on_chunk) = recorder();
    let operation = RunConversationOperation::<Value>::new("agents/1-A", "conv/3|")
        .unwrap()
        .stream("text", on_chunk);
    let mut command = command(&operation);
    process(
        &mut command,
        ok_response(
            "\"Chunk1\"\n\n\"Chunk2\"\n  \n{\"ConversationId\":\"conv/3-A\",\"Response\":{\"text\":\"Done\"},\"ChangeVector\":\"A:3-xyz\",\"ActionRequests\":[]}\n",
        ),
    )
    .await
    .unwrap();
    assert_eq!(recorded(&chunks), ["Chunk1", "Chunk2"]);
    assert_eq!(command.into_result().response.unwrap()["text"], "Done");
}

// Port of the Node.js client's AiStreamingTest "should stream raw text chunks and return the
// full text as the response".
#[tokio::test]
async fn streams_raw_text_and_returns_the_whole_text() {
    let (chunks, on_chunk) = recorder();
    let operation = RunConversationOperation::<String>::new("agents/1-A", "conv/6|")
        .unwrap()
        .output_options(AiOutputOptions::no_schema())
        .stream("", on_chunk);
    let mut command = command(&operation);
    process(
        &mut command,
        ok_response(
            "\"Hello\"\n\" world\"\n{\"ConversationId\":\"conv/6-A\",\"Response\":\"Hello world\",\"ChangeVector\":\"A:6-xyz\",\"ActionRequests\":[]}\n",
        ),
    )
    .await
    .unwrap();
    assert_eq!(recorded(&chunks), ["Hello", " world"]);
    assert_eq!(
        command.into_result().response.as_deref(),
        Some("Hello world")
    );
}

// Port of the Node.js client's AiStreamingTest "should throw the server error written into the
// stream after streaming started".
#[tokio::test]
async fn a_server_error_after_streaming_started_is_raised() {
    let (chunks, on_chunk) = recorder();
    let operation = RunConversationOperation::<Value>::new("agents/1-A", "conv/4|")
        .unwrap()
        .stream("answer", on_chunk);
    let mut command = command(&operation);
    let error = process(
        &mut command,
        ok_response(concat!(
            "\"Hello\"\n",
            r#"{"Url":"/databases/db/ai/agent","Type":"Raven.Client.Exceptions.AiException","Message":"Failed to talk to the agent","Error":"Raven.Client.Exceptions.AiException: Failed to talk to the agent ---> Raven.Client.Exceptions.RefusedToAnswerException: I'm sorry, I can't help with that."}"#,
            "\n"
        )),
    )
    .await
    .unwrap_err();
    // C#'s ExceptionDispatcher.Get(json, HttpStatusCode.OK).
    let Error::Ai { message } = &error else {
        panic!("expected an AI error, got {error:?}");
    };
    assert!(message.contains("RefusedToAnswerException"));
    assert!(message.contains("I'm sorry, I can't help with that."));
    assert!(
        message.ends_with("The server at /databases/db/ai/agent responded with status code: OK.")
    );
    assert_eq!(recorded(&chunks), ["Hello"]);
    assert!(command.result.is_none());
}

#[tokio::test]
async fn a_refusal_after_streaming_started_keeps_its_type() {
    let (_, on_chunk) = recorder();
    let operation = RunConversationOperation::<Value>::new("agents/1-A", "conv/4|")
        .unwrap()
        .stream("answer", on_chunk);
    let mut command = command(&operation);
    let error = process(
        &mut command,
        ok_response(
            r#"{"Url":"/databases/db/ai/agent","Type":"Raven.Client.Exceptions.RefusedToAnswerException","Message":"no","Error":"Raven.Client.Exceptions.RefusedToAnswerException: no"}"#,
        ),
    )
    .await
    .unwrap_err();
    assert!(matches!(error, Error::RefusedToAnswer { .. }), "{error:?}");
}

#[tokio::test]
async fn an_empty_type_is_not_an_error() {
    let (_, on_chunk) = recorder();
    let operation = RunConversationOperation::<Value>::new("agents/1-A", "conv/4|")
        .unwrap()
        .stream("answer", on_chunk);
    let mut command = command(&operation);
    process(
        &mut command,
        ok_response(r#"{"Type":"","ConversationId":"conv/4-A","Response":{"answer":"x"}}"#),
    )
    .await
    .unwrap();
    assert_eq!(
        command.into_result().conversation_id.as_deref(),
        Some("conv/4-A")
    );
}

#[tokio::test]
async fn a_stream_without_its_result_fails() {
    let (chunks, on_chunk) = recorder();
    let operation = RunConversationOperation::<Value>::new("agents/1-A", "conv/4|")
        .unwrap()
        .stream("answer", on_chunk);
    for body in ["\"partial\"\n\"answer\"", ""] {
        let mut command = command(&operation);
        let error = process(&mut command, ok_response(body)).await.unwrap_err();
        assert!(
            matches!(&error, Error::InvalidData { message, .. } if message.contains("without its result")),
            "{error:?}"
        );
    }
    assert_eq!(recorded(&chunks), ["partial", "answer"]);

    // A 204 is read as an empty stream rather than leaving no result.
    let mut command = command(&operation);
    let error = process(
        &mut command,
        RavenResponse::from_bytes("u", StatusCode::NO_CONTENT, HeaderMap::new(), ""),
    )
    .await
    .unwrap_err();
    assert!(matches!(error, Error::InvalidData { .. }));
}

#[tokio::test]
async fn an_unreadable_chunk_fails() {
    let (_, on_chunk) = recorder();
    let operation = RunConversationOperation::<Value>::new("agents/1-A", "conv/4|")
        .unwrap()
        .stream("answer", on_chunk);
    let mut command = command(&operation);
    let error = process(&mut command, ok_response("\"fine\"\nnot json\n{}"))
        .await
        .unwrap_err();
    assert!(matches!(error, Error::InvalidData { .. }), "{error:?}");
}

#[tokio::test]
async fn chunks_that_are_not_strings_are_passed_as_json() {
    let (chunks, on_chunk) = recorder();
    let operation = RunConversationOperation::<Value>::new("agents/1-A", "conv/4|")
        .unwrap()
        .stream("answer", on_chunk);
    let mut command = command(&operation);
    process(&mut command, ok_response("42\ntrue\n[1]\n{}"))
        .await
        .unwrap();
    assert_eq!(recorded(&chunks), ["42", "true", "[1]"]);
}

#[tokio::test]
async fn a_callback_error_stops_the_turn() {
    let calls = Arc::new(Mutex::new(0));
    let counter = Arc::clone(&calls);
    let operation = RunConversationOperation::<Value>::new("agents/1-A", "conv/4|")
        .unwrap()
        .stream("answer", move |chunk: String| {
            *counter.lock().unwrap() += 1;
            async move {
                if chunk == "stop" {
                    Err(std::io::Error::other("the client went away"))
                } else {
                    Ok(())
                }
            }
        });
    let mut command = command(&operation);
    let error = process(
        &mut command,
        ok_response("\"go\"\n\"stop\"\n\"never\"\n{\"ConversationId\":\"c/1\"}"),
    )
    .await
    .unwrap_err();
    let Error::Callback { message, source } = &error else {
        panic!("expected a callback error, got {error:?}");
    };
    assert!(message.contains("the client went away"));
    assert_eq!(source.to_string(), "the client went away");
    assert_eq!(*calls.lock().unwrap(), 2);
    assert!(command.result.is_none());
}

#[tokio::test]
async fn the_callback_runs_on_each_chunk_before_the_next_is_read() {
    // An asynchronous callback: the next line waits for its future.
    let order = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&order);
    let operation = RunConversationOperation::<Value>::new("agents/1-A", "conv/4|")
        .unwrap()
        .stream("answer", move |chunk: String| {
            let log = Arc::clone(&log);
            async move {
                log.lock().unwrap().push(format!("start {chunk}"));
                tokio::task::yield_now().await;
                log.lock().unwrap().push(format!("end {chunk}"));
                Ok::<_, Infallible>(())
            }
        });
    let mut command = command(&operation);
    process(&mut command, ok_response("\"a\"\n\"b\"\n{}"))
        .await
        .unwrap();
    assert_eq!(
        *order.lock().unwrap(),
        ["start a", "end a", "start b", "end b"]
    );
}

/// The body of a streamed turn with what makes splitting it hard: escapes, multibyte UTF-8,
/// `\r\n` line ends, and a long result.
const AWKWARD: &str = concat!(
    "\"Bonjour, \\\"monde\\\"\"\r\n",
    "\"caf\u{e9} \u{1F600}\"\r\n",
    "\"line\\nbreak\"\r\n",
    "\"\"\r\n",
    r#"{"ConversationId":"chats/0000000000000000007-A","ChangeVector":"A:7-q","Response":{"message":"Bonjour, \"monde\" café 😀\nline"},"#,
    r#""TotalUsage":{"PromptTokens":1,"CompletionTokens":2,"TotalTokens":3,"CachedTokens":0,"ReasoningTokens":0},"#,
    r#""Usage":{"PromptTokens":1,"CompletionTokens":2,"TotalTokens":3,"CachedTokens":0,"ReasoningTokens":0},"#,
    r#""Elapsed":"00:00:01.2500000","ActionRequests":[{"Name":"lookup","ToolId":"call_9","Arguments":"{}","Type":"UserAction"}]}"#,
    "\r\n"
);

fn callback(chunks: &Arc<Mutex<Vec<String>>>) -> ChunkCallback {
    let seen = Arc::clone(chunks);
    Arc::new(Mutex::new(move |chunk: String| -> ChunkFuture {
        seen.lock().unwrap().push(chunk);
        async { Ok(()) }.boxed()
    }))
}

async fn read_in_pieces(pieces: Vec<Vec<u8>>) -> (Vec<String>, ConversationResult<Message>) {
    let chunks = Arc::new(Mutex::new(Vec::new()));
    let body = stream::iter(pieces.into_iter().map(|piece| Ok(Bytes::from(piece))));
    let result = read_streamed_result(body, StatusCode::OK, "u", &callback(&chunks))
        .await
        .unwrap();
    let seen = recorded(&chunks);
    (seen, result)
}

fn check(chunks: &[String], result: &ConversationResult<Message>) {
    assert_eq!(
        chunks,
        [
            "Bonjour, \"monde\"",
            "caf\u{e9} \u{1F600}",
            "line\nbreak",
            ""
        ]
    );
    assert_eq!(
        result.response.as_ref().unwrap().message,
        "Bonjour, \"monde\" caf\u{e9} \u{1F600}\nline"
    );
    assert_eq!(
        result.conversation_id.as_deref(),
        Some("chats/0000000000000000007-A")
    );
    assert_eq!(result.elapsed, Duration::from_millis(1250));
    assert_eq!(result.action_requests[0].tool_id, "call_9");
    assert_eq!(
        result.action_requests[0].request_type,
        AiAgentActionRequestType::UserAction
    );
}

#[tokio::test]
async fn chunks_split_at_any_byte_read_the_same() {
    let bytes = AWKWARD.as_bytes();
    // Two pieces, split at every position (inside escapes, UTF-8 sequences and "\r\n").
    for at in 0..=bytes.len() {
        let (chunks, result) =
            read_in_pieces(vec![bytes[..at].to_vec(), bytes[at..].to_vec()]).await;
        check(&chunks, &result);
    }
    // One byte at a time, with empty pieces in between.
    let pieces = bytes.iter().flat_map(|&b| [vec![b], Vec::new()]).collect();
    let (chunks, result) = read_in_pieces(pieces).await;
    check(&chunks, &result);
}

/// A streamed turn as a 7.2.11 server sent it: `tests/fixtures/ai_conversations/plain_text/
/// turn_2.response.ndjson`, byte for byte (each chunk line ends with CRLF; the result's line
/// has no line end).
const RECORDED_STREAM: &str = concat!(
    "\"Still \"\r\n",
    "\"sunny \"\r\n",
    "\"tomorr\"\r\n",
    "\"ow.\"\r\n",
    r#"{"ConversationId":"chats/0000000000000000001-A","ChangeVector":"A:3-LBhvED9vF0GGGejAzxBgLg","Response":"Still sunny tomorrow.","ActionRequests":[],"TotalUsage":{"PromptTokens":42,"CompletionTokens":16,"TotalTokens":58,"CachedTokens":6,"ReasoningTokens":0},"Usage":{"PromptTokens":21,"CompletionTokens":8,"TotalTokens":29,"CachedTokens":3,"ReasoningTokens":0},"Elapsed":"00:00:00.2112850","ToolsIterations":1}"#
);

#[tokio::test]
async fn a_recorded_stream_split_at_any_byte_reads_the_same() {
    async fn read(pieces: Vec<Vec<u8>>) -> (Vec<String>, ConversationResult<String>) {
        let chunks = Arc::new(Mutex::new(Vec::new()));
        let body = stream::iter(pieces.into_iter().map(|piece| Ok(Bytes::from(piece))));
        let result = read_streamed_result(body, StatusCode::OK, "u", &callback(&chunks))
            .await
            .unwrap();
        (recorded(&chunks), result)
    }
    fn check(chunks: &[String], result: &ConversationResult<String>) {
        assert_eq!(chunks, ["Still ", "sunny ", "tomorr", "ow."]);
        assert_eq!(result.response.as_deref(), Some("Still sunny tomorrow."));
        assert_eq!(
            result.change_vector.as_deref(),
            Some("A:3-LBhvED9vF0GGGejAzxBgLg")
        );
        assert_eq!(result.elapsed, Duration::from_nanos(211_285_000));
        assert_eq!(result.total_usage.unwrap().total_tokens, 58);
    }
    let bytes = RECORDED_STREAM.as_bytes();
    for at in 0..=bytes.len() {
        let (chunks, result) = read(vec![bytes[..at].to_vec(), bytes[at..].to_vec()]).await;
        check(&chunks, &result);
    }
    let (chunks, result) = read(bytes.iter().map(|&b| vec![b]).collect()).await;
    check(&chunks, &result);
}

#[tokio::test]
async fn every_line_ending_and_a_byte_order_mark_are_read() {
    for ending in ["\n", "\r\n", "\r"] {
        let body = format!(
            "\u{feff}\"a\"{ending}\"b\"{ending}{{\"Response\":{{\"message\":\"ab\"}}}}{ending}"
        );
        let bytes = body.as_bytes();
        for at in 0..=bytes.len() {
            let (chunks, result) =
                read_in_pieces(vec![bytes[..at].to_vec(), bytes[at..].to_vec()]).await;
            assert_eq!(chunks, ["a", "b"], "ending {ending:?}, split at {at}");
            assert_eq!(result.response.unwrap().message, "ab");
        }
    }
}

#[tokio::test]
async fn what_follows_the_result_is_ignored() {
    let (chunks, result) = read_in_pieces(vec![
        b"\"a\"\n{\"Response\":{\"message\":\"done\"}}\n\"late\"\nnot json".to_vec(),
    ])
    .await;
    assert_eq!(chunks, ["a"]);
    assert_eq!(result.response.unwrap().message, "done");
}

#[tokio::test]
async fn a_transport_error_while_streaming_is_returned() {
    let chunks = Arc::new(Mutex::new(Vec::new()));
    let body = stream::iter([
        Ok(Bytes::from_static(b"\"a\"\n")),
        Err(Error::invalid_operation("connection reset")),
    ]);
    let error = read_streamed_result::<Value>(body, StatusCode::OK, "u", &callback(&chunks))
        .await
        .unwrap_err();
    assert!(matches!(&error, Error::InvalidOperation { message } if message == "connection reset"));
    assert_eq!(recorded(&chunks), ["a"]);
}

// ----- LineReader -----

#[test]
fn line_reader_splits_like_stream_reader() {
    let mut reader = LineReader::default();
    reader.push(b"one\r");
    assert_eq!(reader.next_line(false), None, "a '\\n' may follow");
    reader.push(b"\ntwo\rthree\n\nfour");
    assert_eq!(reader.next_line(false).as_deref(), Some(&b"one"[..]));
    assert_eq!(reader.next_line(false).as_deref(), Some(&b"two"[..]));
    assert_eq!(reader.next_line(false).as_deref(), Some(&b"three"[..]));
    assert_eq!(reader.next_line(false).as_deref(), Some(&b""[..]));
    assert_eq!(reader.next_line(false), None);
    assert_eq!(reader.next_line(true).as_deref(), Some(&b"four"[..]));
    assert_eq!(reader.next_line(true), None);

    let mut reader = LineReader::default();
    reader.push(b"last\r");
    assert_eq!(reader.next_line(true).as_deref(), Some(&b"last"[..]));
    assert_eq!(reader.next_line(true), None);

    let mut reader = LineReader::default();
    reader.push(&[0xEF, 0xBB]);
    assert_eq!(reader.next_line(false), None);
    reader.push(&[0xBF, b'x', b'\n']);
    assert_eq!(reader.next_line(false).as_deref(), Some(&b"x"[..]));
}

// ----- Through the request executor -----

/// A one-route HTTP server that answers the turn in two parts, and waits between them until
/// the client has handled the first chunk: the turn completes only if chunks reach the
/// callback while the response is still arriving.
#[tokio::test]
async fn streams_chunks_as_they_arrive_through_the_request_executor() {
    use crate::DocumentStore;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;
    use tokio::sync::mpsc;

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let (first_chunk_seen, mut wait_for_first_chunk) = mpsc::unbounded_channel::<()>();
    let (requests_out, mut requests) = mpsc::unbounded_channel::<(String, Vec<u8>)>();

    let server = tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut data = Vec::new();
            let mut buffer = [0u8; 4096];
            let head_end = loop {
                let read = socket.read(&mut buffer).await.unwrap();
                assert!(read > 0, "the request ended early");
                data.extend_from_slice(&buffer[..read]);
                if let Some(at) = data.windows(4).position(|w| w == b"\r\n\r\n") {
                    break at + 4;
                }
            };
            let head = String::from_utf8_lossy(&data[..head_end]).into_owned();
            let length = head
                .lines()
                .find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.eq_ignore_ascii_case("content-length")
                        .then(|| value.trim().parse::<usize>().ok())
                        .flatten()
                })
                .unwrap_or(0);
            while data.len() < head_end + length {
                let read = socket.read(&mut buffer).await.unwrap();
                data.extend_from_slice(&buffer[..read]);
            }
            let path = head.split_whitespace().nth(1).unwrap().to_owned();
            if !path.starts_with("/databases/db/ai/agent") {
                let reply =
                    "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                socket.write_all(reply.as_bytes()).await.unwrap();
                continue;
            }
            requests_out
                .send((path, data[head_end..head_end + length].to_vec()))
                .unwrap();
            let first = "\"Hel\"\n";
            let rest = "\"lo\"\n{\"ConversationId\":\"chats/1-A\",\"ChangeVector\":\"A:1-x\",\"Response\":{\"message\":\"Hello\"},\"ActionRequests\":[]}\n";
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                first.len() + rest.len()
            );
            socket.write_all(head.as_bytes()).await.unwrap();
            socket.write_all(first.as_bytes()).await.unwrap();
            socket.flush().await.unwrap();
            wait_for_first_chunk.recv().await.unwrap();
            socket.write_all(rest.as_bytes()).await.unwrap();
            socket.shutdown().await.unwrap();
            return;
        }
    });

    let store = DocumentStore::builder()
        .urls([url.as_str()])
        .database("db")
        .conventions(
            DocumentConventions::builder()
                .disable_topology_updates(true)
                .use_http_compression(false)
                .build()
                .unwrap(),
        )
        .initialize()
        .unwrap();
    let chunks = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&chunks);
    let operation = RunConversationOperation::<Message>::new("support", "chats|")
        .unwrap()
        .user_prompt(["Say hello"])
        .stream("message", move |chunk: String| {
            seen.lock().unwrap().push(chunk);
            let _ = first_chunk_seen.send(());
            async { Ok::<_, Infallible>(()) }
        });
    let result = tokio::time::timeout(Duration::from_secs(10), store.maintenance().send(operation))
        .await
        .expect("the chunks reach the callback while the response arrives")
        .unwrap();
    assert_eq!(recorded(&chunks), ["Hel", "lo"]);
    assert_eq!(result.response.unwrap().message, "Hello");
    assert_eq!(result.change_vector.as_deref(), Some("A:1-x"));

    let (path, body) = requests.recv().await.unwrap();
    let (path, raft_request_id) = path.rsplit_once("&raft-request-id=").unwrap();
    assert_eq!(
        path,
        "/databases/db/ai/agent?conversationId=chats%7C&agentId=support&streaming=true&streamPropertyPath=message&cancelPendingActionTools=False"
    );
    assert_eq!(raft_request_id.len(), 36);
    assert_eq!(
        String::from_utf8(body).unwrap(),
        r#"{"ActionResponses":[],"ArtificialActions":[],"CreationOptions":{"ExpirationInSec":null,"MaxModelIterationsPerCall":null,"Parameters":null},"UserPrompt":[{"type":"text","text":"Say hello"}]}"#
    );
    server.await.unwrap();
}
