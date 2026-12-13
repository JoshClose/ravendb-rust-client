//! Ports of `Raven.Client/Documents/Operations/AI/Agents/RunConversationOperation.cs` (the
//! operation and its `RunConversationOperationCommand`) and `ConversionRequestBody.cs`.
//!
//! # Streaming
//!
//! With [`RunConversationOperation::stream`], the server sends the answer as it is
//! generated: one line per chunk of one property of the answer (each a JSON string), then
//! the turn's result as one JSON object on a line of its own. If the turn fails after
//! streaming started, that last line is the server's error object instead, and the
//! operation fails with that error, as C# throws it.
//!
//! The chunk callback has the shape of the crate's other per-item asynchronous callbacks
//! (the subscription worker's batch processor): an `FnMut` that returns a future of
//! `Result<(), E>`. That is C#'s `Func<string, Task>`: the response is read no further
//! until the future completes, and an error stops the turn, as an exception from the C#
//! callback does (here as [`Error::Callback`]). Like every operation, a turn is canceled by
//! dropping its future.

use super::{AiAgentActionResponse, AiAgentArtificialActionResponse, ConversationResult};
use crate::documents::ai::{AiConversationCreationOptions, AiOutputOptions, ContentPart};
use crate::documents::commands::batches::{
    CommandData, StreamFailure, multipart_body, stream_failure_error, validate_attachment_streams,
};
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::MaintenanceOperation;
use crate::documents::operations::attachments::AttachmentContent;
use crate::exceptions::{BoxError, Error, Result, dispatcher};
use crate::http::raven_command::take_result;
use crate::http::request_executor::compression_encoding;
use crate::http::{
    HttpCache, RavenCommand, RavenRequest, RavenResponse, RequestBody, ResponseDisposeHandling,
    ResponseType, ServerNode,
};
use crate::util::{RaftIdGenerator, escape_data_string};
use bytes::Bytes;
use futures_util::future::BoxFuture;
use futures_util::{FutureExt, Stream, StreamExt};
use http::StatusCode;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use serde_json::value::RawValue;
use std::fmt;
use std::future::Future;
use std::marker::PhantomData;
use std::sync::{Arc, Mutex, PoisonError};

type ChunkFuture = BoxFuture<'static, std::result::Result<(), BoxError>>;
type ChunkCallback = Arc<Mutex<dyn FnMut(String) -> ChunkFuture + Send>>;

/// The streamed property and the callback that gets its chunks.
#[derive(Clone)]
struct Streaming {
    property_path: String,
    on_chunk: ChunkCallback,
}

impl fmt::Debug for Streaming {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Streaming")
            .field("property_path", &self.property_path)
            .finish_non_exhaustive()
    }
}

/// Runs one turn of a conversation with an AI agent (C#'s `RunConversationOperation`): sends
/// the user's prompt, the responses to the actions the model asked for, and any attachments,
/// and returns the model's answer and the actions it asks for next.
///
/// `T` is the type of the answer (C#'s `TSchema`): a type that deserializes from the agent's
/// output, `String` for a turn without a schema
/// ([`AiOutputOptions::no_schema`](crate::documents::ai::AiOutputOptions::no_schema)), or
/// `serde_json::Value`.
///
/// C#'s constructors become [`new`](Self::new) and setters. A conversation id ending with
/// `/` or `|` starts a new conversation, and the server gives it its id
/// ([`ConversationResult::conversation_id`]); with `|` the turn is sent as a Raft command
/// with a request id, as C# sends it.
///
/// ```no_run
/// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// use ravendb_client::documents::ai::AiConversationCreationOptions;
/// use ravendb_client::documents::operations::ai::agents::{
///     AiAgentActionResponse, RunConversationOperation,
/// };
///
/// #[derive(serde::Deserialize)]
/// struct Answer {
///     #[serde(rename = "Answer")]
///     text: String,
/// }
///
/// let options = AiConversationCreationOptions::new().add_parameter("company", "companies/1-A")?;
/// let turn = RunConversationOperation::<Answer>::new("support", "chats/")?
///     .user_prompt(["Where is my order?"])
///     .creation_options(options.clone());
/// let result = store.maintenance().send(turn).await?;
/// let conversation_id = result.conversation_id.clone().unwrap();
///
/// // The model may ask for actions; answer them in the next turn.
/// let responses: Vec<_> = result
///     .action_requests
///     .iter()
///     .map(|request| AiAgentActionResponse::new(&request.tool_id, r#"{"Status":"Shipped"}"#))
///     .collect();
/// let mut next = RunConversationOperation::<Answer>::new("support", conversation_id)?
///     .action_responses(responses)
///     .creation_options(options);
/// if let Some(change_vector) = result.change_vector {
///     next = next.change_vector(change_vector);
/// }
/// let result = store.maintenance().send(next).await?;
/// if let Some(answer) = result.response {
///     println!("{}", answer.text);
/// }
/// # Ok(()) }
/// ```
///
/// Streaming a property of the answer as the model writes it:
///
/// ```no_run
/// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// use ravendb_client::documents::operations::ai::agents::RunConversationOperation;
///
/// let turn = RunConversationOperation::<serde_json::Value>::new("support", "chats/")?
///     .user_prompt(["Tell me a story"])
///     .stream("Answer", |chunk: String| async move {
///         print!("{chunk}");
///         Ok::<_, std::io::Error>(())
///     });
/// let result = store.maintenance().send(turn).await?;
/// # Ok(()) }
/// ```
pub struct RunConversationOperation<T> {
    agent_id: String,
    conversation_id: String,
    user_prompt: Vec<ContentPart>,
    action_responses: Vec<AiAgentActionResponse>,
    artificial_actions: Vec<AiAgentArtificialActionResponse>,
    creation_options: Option<AiConversationCreationOptions>,
    change_vector: Option<String>,
    attachment_commands: Option<Vec<Box<dyn CommandData>>>,
    streaming: Option<Streaming>,
    output_options: Option<AiOutputOptions>,
    debug: Option<bool>,
    cancel_pending_action_tools: bool,
    answer: PhantomData<fn() -> T>,
}

impl<T> fmt::Debug for RunConversationOperation<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RunConversationOperation")
            .field("agent_id", &self.agent_id)
            .field("conversation_id", &self.conversation_id)
            .field("user_prompt", &self.user_prompt)
            .field("action_responses", &self.action_responses)
            .field("artificial_actions", &self.artificial_actions)
            .field("creation_options", &self.creation_options)
            .field("change_vector", &self.change_vector)
            .field("attachment_commands", &self.attachment_commands)
            .field("streaming", &self.streaming)
            .field("output_options", &self.output_options)
            .field("debug", &self.debug)
            .field(
                "cancel_pending_action_tools",
                &self.cancel_pending_action_tools,
            )
            .finish()
    }
}

impl<T> RunConversationOperation<T> {
    /// A turn of the conversation `conversation_id` with the agent `agent_id` (C#'s
    /// constructors' first two arguments). Fails, as C# throws, when either is empty.
    pub fn new(agent_id: impl Into<String>, conversation_id: impl Into<String>) -> Result<Self> {
        let agent_id = agent_id.into();
        let conversation_id = conversation_id.into();
        if agent_id.is_empty() {
            return Err(Error::invalid_argument("agentId cannot be null or empty"));
        }
        if conversation_id.is_empty() {
            return Err(Error::invalid_argument(
                "conversationId cannot be null or empty",
            ));
        }
        Ok(Self {
            agent_id,
            conversation_id,
            user_prompt: Vec::new(),
            action_responses: Vec::new(),
            artificial_actions: Vec::new(),
            creation_options: None,
            change_vector: None,
            attachment_commands: None,
            streaming: None,
            output_options: None,
            debug: None,
            cancel_pending_action_tools: false,
            answer: PhantomData,
        })
    }

    /// C#'s `promptParts` (or the obsolete `userPrompt`): the parts of the user's prompt.
    /// Strings become text parts.
    #[must_use]
    pub fn user_prompt<P: Into<ContentPart>>(mut self, parts: impl IntoIterator<Item = P>) -> Self {
        self.user_prompt = parts.into_iter().map(Into::into).collect();
        self
    }

    /// C#'s `actionResponses`: the responses to the actions the model asked for in the
    /// previous turn.
    #[must_use]
    pub fn action_responses(
        mut self,
        responses: impl IntoIterator<Item = AiAgentActionResponse>,
    ) -> Self {
        self.action_responses = responses.into_iter().collect();
        self
    }

    /// C#'s `artificialActions`: tool calls and responses to add to the conversation as if
    /// the model had made them.
    #[must_use]
    pub fn artificial_actions(
        mut self,
        actions: impl IntoIterator<Item = AiAgentArtificialActionResponse>,
    ) -> Self {
        self.artificial_actions = actions.into_iter().collect();
        self
    }

    /// C#'s `options`: the conversation's parameters and expiration. The defaults are sent
    /// when it isn't set.
    #[must_use]
    pub fn creation_options(mut self, options: AiConversationCreationOptions) -> Self {
        self.creation_options = Some(options);
        self
    }

    /// C#'s `changeVector`: the conversation document's expected change vector (the one the
    /// previous turn returned). The turn fails with [`Error::Concurrency`] when the document
    /// changed since.
    #[must_use]
    pub fn change_vector(mut self, change_vector: impl Into<String>) -> Self {
        self.change_vector = Some(change_vector.into());
        self
    }

    /// C#'s `attachmentsCommands`: attachments to add to the conversation document with the
    /// turn, usually
    /// [`PutAttachmentCommandData`](crate::documents::commands::batches::PutAttachmentCommandData)
    /// and [`CopyAttachmentCommandData`](crate::documents::commands::batches::CopyAttachmentCommandData)
    /// whose document id is `"__this__"` (the conversation).
    ///
    /// When set, even to an empty list, the turn is sent as a `multipart/mixed` request, as C#
    /// sends it: the turn's JSON, then `{"Commands":[…]}`, then each attachment's content.
    /// The two JSON parts are compressed as the conventions say (`use_http_compression` and
    /// `http_compression_algorithm`) and name their `Content-Encoding`; the attachments are
    /// sent as they are.
    ///
    /// The body is streamed, as a batch with attachments is (see
    /// [`SingleNodeBatchCommand`](crate::documents::commands::batches::SingleNodeBatchCommand)):
    /// content given as a [`StreamBody`](crate::http::StreamBody) is read while the turn is
    /// sent. A stream is read once, so each put needs its own, and a turn whose stream was
    /// read can't be sent again (to another node after a failure): that fails with
    /// [`Error::InvalidOperation`]. Give the content as bytes when the turn must survive a
    /// failover.
    #[must_use]
    pub fn attachment_commands(mut self, commands: Vec<Box<dyn CommandData>>) -> Self {
        self.attachment_commands = Some(commands);
        self
    }

    /// C#'s `streamPropertyPath` and `streamedChunksCallback`: streams the answer's property
    /// `property_path` as the model writes it, calling `on_chunk` with each chunk in order.
    /// An empty path streams an answer without a schema (a `String` answer). The turn's
    /// result still has the whole answer.
    ///
    /// The response is read no further until `on_chunk`'s future completes. An error from it
    /// stops the turn with [`Error::Callback`].
    #[must_use]
    pub fn stream<F, Fut, E>(mut self, property_path: impl Into<String>, mut on_chunk: F) -> Self
    where
        F: FnMut(String) -> Fut + Send + 'static,
        Fut: Future<Output = std::result::Result<(), E>> + Send + 'static,
        E: Into<BoxError> + 'static,
    {
        let callback = move |chunk: String| -> ChunkFuture {
            let future = on_chunk(chunk);
            async move { future.await.map_err(Into::into) }.boxed()
        };
        self.streaming = Some(Streaming {
            property_path: property_path.into(),
            on_chunk: Arc::new(Mutex::new(callback)),
        });
        self
    }

    /// C#'s `outputOptions`: the shape of this turn's answer, overriding the agent's.
    #[must_use]
    pub fn output_options(mut self, options: AiOutputOptions) -> Self {
        self.output_options = Some(options);
        self
    }

    /// C#'s internal `debug`: sent as `debug=True` or `debug=False` when set. C# keeps it to
    /// its own tests.
    #[must_use]
    pub fn debug(mut self, debug: bool) -> Self {
        self.debug = Some(debug);
        self
    }

    /// C#'s internal `cancelPendingActionTools` (default `false`): asks the server to drop
    /// the actions the model is still waiting for instead of expecting their responses. C#'s
    /// conversation sets it for its first turn when asked to.
    #[must_use]
    pub fn cancel_pending_action_tools(mut self, cancel: bool) -> Self {
        self.cancel_pending_action_tools = cancel;
        self
    }
}

/// Port of the internal `ConversionRequestBody`, in the order its `ToJson` writes it.
/// `AttachmentCommands` isn't part of it: they go in a multipart part of their own.
#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct ConversionRequestBody<'a> {
    action_responses: &'a [AiAgentActionResponse],
    artificial_actions: &'a [AiAgentArtificialActionResponse],
    creation_options: &'a AiConversationCreationOptions,
    user_prompt: &'a [ContentPart],
    #[serde(skip_serializing_if = "Option::is_none")]
    output_options: Option<&'a AiOutputOptions>,
}

/// The multipart parts after the turn's JSON.
#[derive(Debug, Clone)]
struct Attachments {
    /// `{"Commands":[…]}`.
    commands: Bytes,
    /// Each attachment's content, in the commands' order.
    contents: Vec<AttachmentContent>,
}

impl<T: DeserializeOwned + Send + 'static> MaintenanceOperation for RunConversationOperation<T> {
    type Command = RunConversationCommand<T>;

    fn get_command(&self, conventions: &DocumentConventions) -> Result<Self::Command> {
        let default_options = AiConversationCreationOptions::default();
        let body = serde_json::to_vec(&ConversionRequestBody {
            action_responses: &self.action_responses,
            artificial_actions: &self.artificial_actions,
            creation_options: self.creation_options.as_ref().unwrap_or(&default_options),
            user_prompt: &self.user_prompt,
            output_options: self.output_options.as_ref(),
        })
        .map_err(|e| Error::serialization("the conversation turn", e))?;

        let attachments = match &self.attachment_commands {
            None => None,
            Some(commands) => {
                #[derive(Serialize)]
                #[serde(rename_all = "PascalCase")]
                struct Commands<'a> {
                    commands: &'a [Box<RawValue>],
                }
                let json = commands
                    .iter()
                    .map(|command| command.to_json(conventions))
                    .collect::<Result<Vec<_>>>()?;
                // Port of the command's constructor: the streams are checked when the
                // command is made (PutAttachmentCommandHelper.TryValidateStream skips content
                // that is already in remote storage, and so does `attachment_content`).
                let contents: Vec<&AttachmentContent> = commands
                    .iter()
                    .filter_map(|command| command.attachment_content())
                    .collect();
                validate_attachment_streams(&contents)?;
                Some(Attachments {
                    commands: serde_json::to_vec(&Commands { commands: &json })
                        .map(Bytes::from)
                        .map_err(|e| Error::serialization("the attachment commands", e))?,
                    contents: contents.into_iter().cloned().collect(),
                })
            }
        };

        // C# gives the command a Raft request id only for a new conversation whose id ends
        // with '|'; otherwise it is empty, and still sent.
        let raft_unique_request_id = if self.conversation_id.ends_with('|') {
            RaftIdGenerator::new_id()
        } else {
            RaftIdGenerator::dont_care_id()
        };

        Ok(RunConversationCommand {
            agent_id: self.agent_id.clone(),
            conversation_id: self.conversation_id.clone(),
            change_vector: self.change_vector.clone(),
            streaming: self.streaming.clone(),
            debug: self.debug,
            cancel_pending_action_tools: self.cancel_pending_action_tools,
            body: Bytes::from(body),
            attachments,
            encoding: compression_encoding(conventions),
            stream_failure: StreamFailure::default(),
            raft_unique_request_id,
            result: None,
        })
    }
}

/// `POST /databases/{database}/ai/agent?conversationId=…&agentId=…` (C#'s internal
/// `RunConversationOperationCommand`, a Raft command).
pub struct RunConversationCommand<T> {
    agent_id: String,
    conversation_id: String,
    change_vector: Option<String>,
    streaming: Option<Streaming>,
    debug: Option<bool>,
    cancel_pending_action_tools: bool,
    body: Bytes,
    attachments: Option<Attachments>,
    /// The `Content-Encoding` of the JSON parts of a multipart turn (C#'s
    /// `BlittableJsonContent` with the conventions).
    encoding: Option<&'static str>,
    /// Why an attachment's stream failed while the turn was sent, for the error of the next
    /// attempt.
    stream_failure: StreamFailure,
    raft_unique_request_id: String,
    result: Option<ConversationResult<T>>,
}

impl<T> fmt::Debug for RunConversationCommand<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RunConversationCommand")
            .field("agent_id", &self.agent_id)
            .field("conversation_id", &self.conversation_id)
            .field("change_vector", &self.change_vector)
            .field("streaming", &self.streaming)
            .field("debug", &self.debug)
            .field(
                "cancel_pending_action_tools",
                &self.cancel_pending_action_tools,
            )
            .field("raft_unique_request_id", &self.raft_unique_request_id)
            .finish_non_exhaustive()
    }
}

/// .NET's `bool.ToString()`, which C# interpolates into the URL.
fn dotnet_bool(value: bool) -> &'static str {
    if value { "True" } else { "False" }
}

impl<T: DeserializeOwned + Send + 'static> RunConversationCommand<T> {
    /// Port of `SetResponseRawAsync`: reads the streamed chunks and then the result.
    async fn read_stream(&mut self, response: RavenResponse) -> Result<()> {
        let Some(streaming) = &self.streaming else {
            return Err(Error::invalid_response());
        };
        let on_chunk = Arc::clone(&streaming.on_chunk);
        let status = response.status();
        let url = response.url().to_owned();
        let result = read_streamed_result(response.into_stream(), status, &url, &on_chunk).await?;
        self.result = Some(result);
        Ok(())
    }
}

impl<T: DeserializeOwned + Send + 'static> RavenCommand for RunConversationCommand<T> {
    type Result = ConversationResult<T>;

    fn is_read_request(&self) -> bool {
        false
    }

    fn response_type(&self) -> ResponseType {
        if self.streaming.is_some() {
            ResponseType::Raw
        } else {
            ResponseType::Object
        }
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        let mut url = format!(
            "{}/databases/{}/ai/agent?conversationId={}&agentId={}",
            node.url,
            node.database,
            escape_data_string(&self.conversation_id),
            escape_data_string(&self.agent_id)
        );
        if let Some(change_vector) = &self.change_vector {
            url.push_str("&changeVector=");
            url.push_str(&escape_data_string(change_vector));
        }
        if let Some(streaming) = &self.streaming {
            url.push_str("&streaming=true&streamPropertyPath=");
            url.push_str(&escape_data_string(&streaming.property_path));
        }
        if let Some(debug) = self.debug {
            url.push_str("&debug=");
            url.push_str(dotnet_bool(debug));
        }
        url.push_str("&cancelPendingActionTools=");
        url.push_str(dotnet_bool(self.cancel_pending_action_tools));

        let Some(attachments) = &self.attachments else {
            return Ok(RavenRequest::post(url).with_body(RequestBody::Json(self.body.clone())));
        };
        // C# rewinds the streams here (PutAttachmentCommandHelper.PrepareStream); a stream
        // that was read can't be.
        let contents: Vec<&AttachmentContent> = attachments.contents.iter().collect();
        if let Err(error) = validate_attachment_streams(&contents) {
            return Err(stream_failure_error(
                &self.stream_failure,
                "conversation turn",
                error,
            ));
        }
        let boundary = uuid::Uuid::new_v4().to_string();
        let body = multipart_body(
            &[&self.body, &attachments.commands],
            self.encoding,
            &contents,
            &boundary,
            &self.stream_failure,
        )?;
        let mut request = RavenRequest::post(url).with_body(RequestBody::Stream(body));
        request.add_header(
            http::header::CONTENT_TYPE.as_str(),
            &format!("multipart/mixed; boundary=\"{boundary}\""),
        )?;
        Ok(request)
    }

    /// Port of `SetResponse`: the result of a turn that isn't streamed.
    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        let Some(response) = response else {
            return Err(Error::invalid_response());
        };
        self.result = Some(ConversationResult::from_json(response)?);
        Ok(())
    }

    async fn set_response_raw(&mut self, response: Option<RavenResponse>) -> Result<()> {
        match response {
            Some(response) => self.read_stream(response).await,
            None => Err(Error::invalid_response()),
        }
    }

    /// The default processing, except that every successful response (a `204 No Content`
    /// too) reaches [`set_response`](RavenCommand::set_response) or
    /// [`set_response_raw`](RavenCommand::set_response_raw), so a turn without a result
    /// fails instead of leaving none. The response isn't cached (it answers a `POST`).
    async fn process_response(
        &mut self,
        _cache: &HttpCache,
        response: RavenResponse,
        _url: &str,
    ) -> Result<ResponseDisposeHandling> {
        if self.streaming.is_some() {
            self.read_stream(response).await?;
            return Ok(ResponseDisposeHandling::Automatic);
        }
        if response.status() == StatusCode::NO_CONTENT {
            self.set_response(None, false)?;
            return Ok(ResponseDisposeHandling::Automatic);
        }
        let body = response.bytes().await?;
        self.set_response((!body.is_empty()).then_some(&body[..]), false)?;
        Ok(ResponseDisposeHandling::Automatic)
    }

    fn into_result(self) -> ConversationResult<T> {
        take_result(self.result, "RunConversationCommand")
    }

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}

/// Reads a streamed turn as C#'s `SetResponseRawAsync` does: each line before the result is
/// a chunk (a JSON string) for `on_chunk`; the first line that starts with `{` is the result,
/// or the server's error. Lines end as .NET's `StreamReader.ReadLine` ends them.
///
/// Unlike C#, blank lines are skipped (C# fails on them, the Node.js and Java clients skip
/// them), and a response that ends without a result is an error (C# leaves the result
/// `null`).
async fn read_streamed_result<T: DeserializeOwned>(
    body: impl Stream<Item = Result<Bytes>>,
    status: StatusCode,
    url: &str,
    on_chunk: &ChunkCallback,
) -> Result<ConversationResult<T>> {
    let mut body = std::pin::pin!(body);
    let mut lines = LineReader::default();
    loop {
        let next = body.next().await;
        let end = next.is_none();
        if let Some(bytes) = next {
            lines.push(&bytes?);
        }
        while let Some(line) = lines.next_line(end) {
            let line = String::from_utf8_lossy(&line);
            if line.starts_with('{') {
                return final_result(&line, status, url);
            }
            if line.trim().is_empty() {
                continue;
            }
            let chunk = streamed_chunk(&line)?;
            let future = {
                let mut callback = on_chunk.lock().unwrap_or_else(PoisonError::into_inner);
                callback(chunk)
            };
            future.await.map_err(|source| Error::Callback {
                message: format!("The conversation's streamed chunk callback failed: {source}"),
                source,
            })?;
        }
        if end {
            return Err(Error::InvalidData {
                message: "The streamed conversation response ended without its result.".to_owned(),
                source: None,
            });
        }
    }
}

/// A chunk line: C#'s `JToken.Parse(line).Value<string>()`. A JSON string gives its text;
/// another JSON value gives its JSON text.
fn streamed_chunk(line: &str) -> Result<String> {
    match serde_json::from_str::<Value>(line) {
        Ok(Value::String(text)) => Ok(text),
        Ok(other) => Ok(other.to_string()),
        Err(e) => Err(Error::deserialization(
            "a streamed chunk of the conversation",
            e,
        )),
    }
}

/// The last line: the result, or the server's error when an exception was thrown after
/// streaming had started (HTTP 200), as C# checks for a non-empty `Type`.
fn final_result<T: DeserializeOwned>(
    line: &str,
    status: StatusCode,
    url: &str,
) -> Result<ConversationResult<T>> {
    #[derive(Deserialize)]
    struct ErrorType {
        #[serde(rename = "Type", default)]
        type_name: Option<Value>,
    }
    let probe: ErrorType = serde_json::from_str(line)
        .map_err(|e| Error::deserialization("the conversation result", e))?;
    if let Some(Value::String(type_name)) = &probe.type_name
        && !type_name.is_empty()
    {
        return Err(dispatcher::get_from_json(line.as_bytes(), status, url));
    }
    ConversationResult::from_json(line.as_bytes())
}

/// Splits a byte stream into lines as .NET's `StreamReader.ReadLine` does: `\n`, `\r\n` or a
/// lone `\r` ends a line, the last line needs no terminator, and a UTF-8 byte order mark at
/// the start is skipped. Chunks may split lines (and UTF-8 sequences) anywhere.
#[derive(Debug, Default)]
struct LineReader {
    buffer: Vec<u8>,
    /// Where the next line starts.
    start: usize,
    /// How far past `start` holds no terminator.
    scanned: usize,
    /// Whether the start was checked for a byte order mark.
    bom_checked: bool,
}

impl LineReader {
    fn push(&mut self, bytes: &[u8]) {
        if self.start > 0 {
            self.buffer.drain(..self.start);
            self.scanned -= self.start;
            self.start = 0;
        }
        self.buffer.extend_from_slice(bytes);
    }

    /// The next line, without its terminator. `end` says no more bytes will come.
    fn next_line(&mut self, end: bool) -> Option<Vec<u8>> {
        if !self.bom_checked {
            if self.buffer.len() < 3 && !end {
                return None;
            }
            if self.buffer.starts_with(&[0xEF, 0xBB, 0xBF]) {
                self.start = 3;
                self.scanned = 3;
            }
            self.bom_checked = true;
        }
        let from = self.scanned.max(self.start);
        let found = self.buffer[from..]
            .iter()
            .position(|&b| b == b'\n' || b == b'\r')
            .map(|at| from + at);
        match found {
            Some(at) => {
                let next = match self.buffer[at] {
                    b'\r' if at + 1 == self.buffer.len() && !end => {
                        // A '\n' may follow in the next chunk.
                        self.scanned = at;
                        return None;
                    }
                    b'\r' if self.buffer.get(at + 1) == Some(&b'\n') => at + 2,
                    _ => at + 1,
                };
                let line = self.buffer[self.start..at].to_vec();
                self.start = next;
                self.scanned = next;
                Some(line)
            }
            None if end && self.start < self.buffer.len() => {
                let line = self.buffer[self.start..].to_vec();
                self.start = self.buffer.len();
                self.scanned = self.start;
                Some(line)
            }
            None => {
                self.scanned = self.buffer.len();
                None
            }
        }
    }
}

#[cfg(test)]
mod tests;
