//! Ports of `Raven.Client/Documents/AI/AiConversation.cs` and `IAiConversationOperations.cs`
//! (with `AiHandleErrorStrategy` and `UnhandledActionEventArgs`): a conversation with an AI
//! agent that keeps its state between turns and runs the model's actions with handlers.
//!
//! [`AiConversation`] is the port of the internal `AiConversation` class. C# returns it as the
//! `IAiConversationOperations` interface; here the struct is public and has the interface's
//! methods, so there is no trait. Its documentation explains the handlers' shape.

use super::{
    AiAnswer, AiConversationCreationOptions, AiConversationResult, AiOperations, AiOutputOptions,
    ContentPart,
};
use crate::documents::commands::batches::{
    CommandData, CopyAttachmentCommandData, PutAttachmentCommandData,
};
use crate::documents::operations::ai::agents::{
    AiAgentActionRequest, AiAgentActionResponse, AiAgentArtificialActionResponse,
    ConversationResult, RunConversationOperation,
};
use crate::documents::operations::attachments::AttachmentContent;
use crate::documents::queries::FieldPath;
use crate::exceptions::{BoxError, Error, Result};
use futures_util::FutureExt;
use futures_util::future::BoxFuture;
use indexmap::IndexMap;
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::any::{Any, TypeId};
use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::future::Future;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// The document id C#'s conversation gives its attachment commands: the conversation document
/// itself.
const THIS_DOCUMENT: &str = "__this__";

/// Port of `AiHandleErrorStrategy`: what happens when an action's handler fails.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum AiHandleErrorStrategy {
    /// Port of `SendErrorsToModel` (the default): the error becomes the action's response, so
    /// the model sees what went wrong and the conversation goes on.
    #[default]
    SendErrorsToModel,
    /// Port of `RaiseImmediately`: the run stops with the error ([`Error::Callback`]).
    RaiseImmediately,
}

/// Port of `UnhandledActionEventArgs`: an action the model asked for that has no handler, for
/// [`AiConversation::on_unhandled_action`].
///
/// C#'s `Sender` (the conversation, to add the action's response) is the
/// [`responder`](Self::responder) here; its `Token` isn't ported (a run is canceled by
/// dropping its future).
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct UnhandledActionEventArgs {
    /// Port of `Action`: the action the model asked for.
    pub action: AiAgentActionRequest,
    /// Adds responses to the conversation (C#'s `Sender.AddActionResponse`).
    pub responder: AiActionResponder,
}

/// Adds responses to the actions a conversation is waiting for: the port of C#'s
/// `AddActionResponse` overloads, as a handle that receivers and the unhandled-action handler
/// can keep (see [handlers](AiConversation#handlers)).
///
/// Every clone adds to the same conversation, from [`AiConversation::responder`]. The
/// responses are sent with the conversation's next turn.
///
/// ```no_run
/// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// use ravendb_client::documents::operations::ai::agents::AiAgentActionRequest;
///
/// let mut chat = store.ai().conversation("support", "chats/", None, None)?;
/// let responder = chat.responder();
/// chat.receive_without_arguments("Ping", move |request: AiAgentActionRequest| {
///     std::future::ready(responder.add_action_response(&request.tool_id, "pong"))
/// })?;
/// # Ok(()) }
/// ```
#[derive(Clone, Default)]
pub struct AiActionResponder {
    responses: Arc<Mutex<IndexMap<String, AiAgentActionResponse>>>,
}

impl fmt::Debug for AiActionResponder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let responses = self.lock();
        f.debug_struct("AiActionResponder")
            .field("tool_ids", &responses.keys().collect::<Vec<_>>())
            .finish()
    }
}

impl AiActionResponder {
    fn lock(&self) -> MutexGuard<'_, IndexMap<String, AiAgentActionResponse>> {
        self.responses
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Port of `AddActionResponse(toolId, string)`: `response` answers the action request
    /// `tool_id`. Fails when either is empty, or when that request already has a response.
    pub fn add_action_response(&self, tool_id: &str, response: impl Into<String>) -> Result<()> {
        let response = response.into();
        require_not_empty(tool_id, "toolId")?;
        require_not_empty(&response, "actionResponse")?;
        let mut responses = self.lock();
        if responses.contains_key(tool_id) {
            return Err(Error::invalid_operation(format!(
                "An action response for tool-id '{tool_id}' was already added. Each tool call \
                 must have exactly one response. If you're using handle, return the value from \
                 the handler (don't call add_action_response manually)."
            )));
        }
        responses.insert(
            tool_id.to_owned(),
            AiAgentActionResponse::new(tool_id, response),
        );
        Ok(())
    }

    /// Port of `AddActionResponse<TResponse>(toolId, response)`: `response`, serialized to
    /// JSON, answers the action request `tool_id`. Fails when it serializes to `null`. A string
    /// would be sent as a JSON string; use [`add_action_response`](Self::add_action_response)
    /// to send text as it is.
    pub fn add_action_response_json<R: Serialize + ?Sized>(
        &self,
        tool_id: &str,
        response: &R,
    ) -> Result<()> {
        require_not_empty(tool_id, "toolId")?;
        let json = serialize_response(tool_id, response)?;
        self.add_action_response(tool_id, json)
    }

    fn is_empty(&self) -> bool {
        self.lock().is_empty()
    }

    /// Takes the responses for the next turn, in the order they were added.
    fn take(&self) -> Vec<AiAgentActionResponse> {
        self.lock()
            .drain(..)
            .map(|(_, response)| response)
            .collect()
    }
}

/// Returned by the handler registrations of [`AiConversation`] (`handle`, `receive` and their
/// forms): sets the action's [`AiHandleErrorStrategy`] (C#'s `aiHandleError` parameter), which
/// is [`SendErrorsToModel`](AiHandleErrorStrategy::SendErrorsToModel) unless set.
///
/// ```no_run
/// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// use ravendb_client::documents::ai::AiHandleErrorStrategy;
///
/// #[derive(serde::Deserialize)]
/// struct Charge {
///     #[serde(rename = "Amount")]
///     amount: f64,
/// }
///
/// let mut chat = store.ai().conversation("billing", "chats/", None, None)?;
/// chat.handle("Charge", |charge: Charge| async move {
///     Ok::<_, std::io::Error>(format!("charged {}", charge.amount))
/// })?
/// .error_strategy(AiHandleErrorStrategy::RaiseImmediately);
/// # Ok(()) }
/// ```
#[derive(Debug)]
pub struct AiActionRegistration<'a> {
    strategy: &'a mut AiHandleErrorStrategy,
}

impl AiActionRegistration<'_> {
    /// Sets what happens when the handler fails.
    pub fn error_strategy(self, strategy: AiHandleErrorStrategy) {
        *self.strategy = strategy;
    }
}

/// Why running an action's handler failed.
enum ActionFailure {
    /// The arguments couldn't be read. Raised whatever the strategy: C# reads them before its
    /// `try`.
    Arguments(Error),
    /// The handler returned an error.
    Handler(BoxError),
    /// The handler's result couldn't be added as the response (empty, `null`, or the request
    /// already has one).
    Response(Error),
}

type ActionFuture = BoxFuture<'static, std::result::Result<(), ActionFailure>>;
type Invocation = Box<dyn FnMut(AiAgentActionRequest) -> ActionFuture + Send>;
type CallbackFuture = BoxFuture<'static, std::result::Result<(), BoxError>>;
type UnhandledActionHandler = Box<dyn FnMut(UnhandledActionEventArgs) -> CallbackFuture + Send>;
type ChunkCallback = Arc<Mutex<dyn FnMut(String) -> CallbackFuture + Send>>;

/// A registered action: C#'s `AiActionContext`.
struct RegisteredAction {
    strategy: AiHandleErrorStrategy,
    invoke: Invocation,
}

/// The streamed property and its callback, shared by every turn of a run.
#[derive(Clone)]
struct StreamTarget {
    property_path: String,
    on_chunk: ChunkCallback,
}

/// A conversation with an AI agent (C#'s `IAiConversationOperations`, from
/// `store.AI.Conversation(…)`): it keeps the conversation's id, change vector and pending
/// actions between turns, runs the model's actions with the handlers registered for them, and
/// answers each turn with an [`AiAnswer`].
///
/// Get one from [`AiOperations::conversation`]. A conversation id ending with `/` or `|`
/// starts a new conversation; the server names it in the first turn ([`id`](Self::id)).
///
/// A turn ([`run`](Self::run) and its forms) sends the prompt, the action responses,
/// artificial actions and attachments added since the last turn, then runs the handlers of
/// the actions the model asks for and sends their responses, until the model answers or an
/// action is left without a response (a [`receive`](Self::receive) handler that didn't add
/// one): then the answer's status is
/// [`ActionRequired`](AiConversationResult::ActionRequired), and
/// [`required_actions`](Self::required_actions) lists what the model asked for.
///
/// `T`, the answer's type, is a type that deserializes from the agent's output, or `String`
/// for an answer without a schema (C# checks for `string` the same way: such a turn is sent
/// with [`AiOutputOptions::no_schema`]).
///
/// ```no_run
/// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// use ravendb_client::documents::ai::{AiConversationCreationOptions, AiConversationResult};
///
/// #[derive(serde::Deserialize)]
/// struct Answer {
///     #[serde(rename = "Answer")]
///     text: String,
/// }
///
/// #[derive(serde::Deserialize)]
/// struct OrderArgs {
///     #[serde(rename = "OrderId")]
///     order_id: String,
/// }
///
/// let options = AiConversationCreationOptions::new().add_parameter("company", "companies/1-A")?;
/// let mut chat = store.ai().conversation("support", "chats/", Some(options), None)?;
/// chat.handle("GetOrderStatus", |args: OrderArgs| async move {
///     Ok::<_, std::io::Error>(serde_json::json!({ "OrderId": args.order_id, "Status": "Shipped" }))
/// })?;
/// chat.set_user_prompt("Where is my order orders/1-A?")?;
/// let answer = chat.run::<Answer>().await?;
/// assert_eq!(answer.status, AiConversationResult::Done);
/// println!("{}: {}", chat.id()?, answer.answer.unwrap().text);
///
/// // Streaming the answer's `Answer` property as the model writes it:
/// chat.set_user_prompt("And my other orders?")?;
/// let answer = chat
///     .stream::<Answer, _, _, _>("Answer", |chunk: String| async move {
///         print!("{chunk}");
///         Ok::<_, std::io::Error>(())
///     })
///     .await?;
/// # Ok(()) }
/// ```
///
/// # Handlers
///
/// The model asks for an action by name; the conversation runs the handler registered for
/// that name and sends what it returns as the action's response in the next turn, all inside
/// one [`run`](Self::run). A handler is an `FnMut` closure that returns a future of
/// `Result<_, E>`, with `E: Into<BoxError>`: the shape of the crate's other per-item
/// asynchronous callbacks (the streamed chunk callback of
/// [`RunConversationOperation::stream`] and the subscription worker's batch processor). C#'s
/// synchronous and asynchronous handler overloads both map to it: a closure with nothing to
/// await returns `std::future::ready(…)` or an `async move` block.
///
/// - The closure is `FnMut + Send + 'static` and its future `Send + 'static`, because the
///   conversation keeps it and calls it again for every request of that action. It gets the
///   action's arguments (and the request, for some forms) by value.
/// - `Err` is C#'s exception. What happens to it is the action's [`AiHandleErrorStrategy`]:
///   by default it goes to the model as the action's response (C#'s
///   `CreateErrorMessageForLlm`); with
///   [`RaiseImmediately`](AiHandleErrorStrategy::RaiseImmediately) the run stops with
///   [`Error::Callback`].
/// - Receivers ([`receive`](Self::receive)) don't answer by returning a value. C#'s receivers
///   capture the conversation and call `AddActionResponse`; a closure here can't borrow the
///   conversation it is stored in, so it captures an [`AiActionResponder`] instead
///   ([`responder`](Self::responder)), which adds responses to the same conversation, from
///   the receiver or later. Or the receiver records the request and the response is added
///   with [`add_action_response`](Self::add_action_response) after the run returns
///   [`ActionRequired`](AiConversationResult::ActionRequired).
///
/// C#'s `CancellationToken` parameters (and the `Token` of the unhandled-action event) aren't
/// ported: a run is canceled by dropping its future.
pub struct AiConversation {
    operations: AiOperations,
    agent_id: String,
    options: Option<AiConversationCreationOptions>,
    debug: Option<bool>,
    cancel_pending_action_tools: bool,
    conversation_id: Option<String>,
    action_requests: Option<Vec<AiAgentActionRequest>>,
    responder: AiActionResponder,
    artificial_actions: Vec<AiAgentArtificialActionResponse>,
    prompt_parts: Vec<ContentPart>,
    change_vector: Option<String>,
    attachment_commands: Vec<Box<dyn CommandData>>,
    invocations: HashMap<String, RegisteredAction>,
    dispatched_tool_ids: HashSet<String>,
    on_unhandled_action: Option<UnhandledActionHandler>,
    /// Answers the turns instead of the server, in the unit tests.
    #[cfg(test)]
    test_server: Option<TestServer>,
}

impl fmt::Debug for AiConversation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut actions: Vec<&String> = self.invocations.keys().collect();
        actions.sort();
        f.debug_struct("AiConversation")
            .field("agent_id", &self.agent_id)
            .field("conversation_id", &self.conversation_id)
            .field("change_vector", &self.change_vector)
            .field("options", &self.options)
            .field("debug", &self.debug)
            .field(
                "cancel_pending_action_tools",
                &self.cancel_pending_action_tools,
            )
            .field("action_requests", &self.action_requests)
            .field("action_responses", &self.responder)
            .field("artificial_actions", &self.artificial_actions)
            .field("prompt_parts", &self.prompt_parts)
            .field("attachment_commands", &self.attachment_commands)
            .field("actions", &actions)
            .field(
                "on_unhandled_action",
                &self.on_unhandled_action.as_ref().map(|_| ".."),
            )
            .finish_non_exhaustive()
    }
}

impl AiConversation {
    /// Port of `AiConversation(aiOperations, agentId, conversationId, options, changeVector)`.
    pub(super) fn new(
        operations: AiOperations,
        agent_id: String,
        conversation_id: String,
        options: Option<AiConversationCreationOptions>,
        change_vector: Option<String>,
    ) -> Result<Self> {
        require_not_empty(&agent_id, "agentId")?;
        require_not_empty(&conversation_id, "conversationId")?;
        Ok(Self {
            operations,
            agent_id,
            options,
            debug: None,
            cancel_pending_action_tools: false,
            conversation_id: Some(conversation_id),
            action_requests: None,
            responder: AiActionResponder::default(),
            artificial_actions: Vec::new(),
            prompt_parts: Vec::new(),
            change_vector,
            attachment_commands: Vec::new(),
            invocations: HashMap::new(),
            dispatched_tool_ids: HashSet::new(),
            on_unhandled_action: None,
            #[cfg(test)]
            test_server: None,
        })
    }

    /// C#'s internal `debug` (from its internal `Conversation` overload): sends `debug=True`
    /// or `debug=False` with every turn. C# keeps it to its own tests.
    #[must_use]
    pub fn debug(mut self, debug: bool) -> Self {
        self.debug = Some(debug);
        self
    }

    /// C#'s internal `cancelPendingActionTools` (default `false`): asks the server, with the
    /// next turn only, to drop the actions the model is still waiting for instead of
    /// expecting their responses.
    #[must_use]
    pub fn cancel_pending_action_tools(mut self, cancel: bool) -> Self {
        self.cancel_pending_action_tools = cancel;
        self
    }

    /// Port of `Id`: the conversation document's id. Fails for a new conversation (an id
    /// ending with `/` or `|`) until a turn ran and the server named it.
    pub fn id(&self) -> Result<&str> {
        match self.conversation_id.as_deref() {
            Some(id) if !id.ends_with('/') && !id.ends_with('|') => Ok(id),
            _ => Err(Error::invalid_operation(
                "This is a new conversation, the ID wasn't set yet, you have to call run() first",
            )),
        }
    }

    /// Port of `ChangeVector`: the conversation document's change vector after the last turn
    /// (or the one given when the conversation was opened). Each turn sends it, so a turn
    /// fails with [`Error::Concurrency`] when the conversation changed elsewhere; the
    /// conversation then takes the document's actual change vector, so the next turn goes
    /// through.
    pub fn change_vector(&self) -> Option<&str> {
        self.change_vector.as_deref()
    }

    /// Port of `RequiredActions`: the actions the model asked for in the last turn. Fails
    /// before the first turn.
    pub fn required_actions(&self) -> Result<&[AiAgentActionRequest]> {
        self.action_requests
            .as_deref()
            .ok_or_else(|| Error::invalid_operation("You must call run() first."))
    }

    /// A handle that adds action responses to this conversation, for receivers and other code
    /// that can't borrow the conversation (see [`AiActionResponder`]).
    pub fn responder(&self) -> AiActionResponder {
        self.responder.clone()
    }

    /// Port of `AddActionResponse(toolId, string)`: `response` answers the action request
    /// `tool_id`; it is sent with the next turn. Fails when either is empty, or when that
    /// request already has a response.
    pub fn add_action_response(
        &mut self,
        tool_id: &str,
        response: impl Into<String>,
    ) -> Result<()> {
        self.responder.add_action_response(tool_id, response)
    }

    /// Port of `AddActionResponse<TResponse>(toolId, response)`: `response`, serialized to
    /// JSON, answers the action request `tool_id`. Fails when it serializes to `null`.
    pub fn add_action_response_json<R: Serialize + ?Sized>(
        &mut self,
        tool_id: &str,
        response: &R,
    ) -> Result<()> {
        self.responder.add_action_response_json(tool_id, response)
    }

    /// Port of `AddArtificialActionWithResponse(toolId, string)`: adds a call of the tool
    /// `tool_id` and its `response` to the conversation, as if the model had made the call,
    /// with the next turn. Fails when either is empty.
    pub fn add_artificial_action_with_response(
        &mut self,
        tool_id: &str,
        response: impl Into<String>,
    ) -> Result<()> {
        let response = response.into();
        require_not_empty(tool_id, "toolId")?;
        require_not_empty(&response, "actionResponse")?;
        self.artificial_actions
            .push(AiAgentArtificialActionResponse::new(tool_id, response));
        Ok(())
    }

    /// Port of `AddArtificialActionWithResponse<TResponse>(toolId, response)`: the same with
    /// `response` serialized to JSON. Fails when it serializes to `null`.
    pub fn add_artificial_action_with_response_json<R: Serialize + ?Sized>(
        &mut self,
        tool_id: &str,
        response: &R,
    ) -> Result<()> {
        require_not_empty(tool_id, "toolId")?;
        let json = serialize_response(tool_id, response)?;
        self.add_artificial_action_with_response(tool_id, json)
    }

    /// Port of `SetUserPrompt`: the next turn's prompt is `prompt`, replacing the parts added
    /// since the last turn. Fails when it is empty.
    pub fn set_user_prompt(&mut self, prompt: impl Into<String>) -> Result<()> {
        let prompt = prompt.into();
        require_not_empty(&prompt, "userPrompt")?;
        self.prompt_parts.clear();
        self.add_user_prompt([prompt])
    }

    /// Port of `AddUserPrompt(params IEnumerable<string>)`: adds text parts to the next turn's
    /// prompt. Fails at the first empty one (the parts before it stay added, as in C#).
    pub fn add_user_prompt<P: Into<String>>(
        &mut self,
        prompts: impl IntoIterator<Item = P>,
    ) -> Result<()> {
        for prompt in prompts {
            let prompt = prompt.into();
            require_not_empty(&prompt, "prompt")?;
            self.prompt_parts.push(ContentPart::text(prompt));
        }
        Ok(())
    }

    /// Port of `AddAttachment(name, stream, contentType)`: attaches `content` to the
    /// conversation document as `name` with the next turn, for the model to read. A
    /// descriptive name helps the model understand the file. Fails, as C# does, when the name
    /// is empty or whitespace.
    ///
    /// `content` is bytes (`Vec<u8>`, [`Bytes`](bytes::Bytes), `&'static [u8]`, `String`) or
    /// a [`StreamBody`](crate::http::StreamBody), which is read while the turn is sent. A
    /// stream is read once: see
    /// [`RunConversationOperation::attachment_commands`](crate::documents::operations::ai::agents::RunConversationOperation::attachment_commands).
    pub fn add_attachment(
        &mut self,
        name: impl Into<String>,
        content: impl Into<AttachmentContent>,
        content_type: &str,
    ) -> Result<()> {
        let command =
            PutAttachmentCommandData::new(THIS_DOCUMENT, name, content, Some(content_type), None)?;
        self.attachment_commands.push(Box::new(command));
        Ok(())
    }

    /// Port of `CopyAttachmentFrom(sourceDocumentId, fileName)`: copies the attachment
    /// `file_name` of the document `source_document_id` to the conversation, under the same
    /// name, with the next turn. Fails when either is empty.
    pub fn copy_attachment_from(
        &mut self,
        source_document_id: &str,
        file_name: &str,
    ) -> Result<()> {
        require_not_empty(source_document_id, "sourceDocumentId")?;
        require_not_empty(file_name, "fileName")?;
        let command = CopyAttachmentCommandData::new(
            source_document_id,
            file_name,
            THIS_DOCUMENT,
            file_name,
            None,
        )?;
        self.attachment_commands.push(Box::new(command));
        Ok(())
    }

    /// Port of `Handle<TArgs, TResult>(actionName, Func<TArgs, Task<TResult>>)` and
    /// `Handle<TArgs>(actionName, Func<TArgs, object>)`: when the model asks for the action
    /// `action_name`, `handler` gets its arguments, read from their JSON as `A`, and what it
    /// returns is sent as the action's response.
    ///
    /// A `String` (or `&'static str`) result is sent as it is, as C# sends a `string`;
    /// anything else is serialized to JSON. An `A` of `String` gets the raw arguments
    /// unparsed, as in C#. Arguments that don't deserialize stop the run with
    /// [`Error::InvalidData`], whatever the error strategy (C# reads them outside its error
    /// handling too).
    ///
    /// Fails when the action already has a handler. The returned registration sets the error
    /// strategy (see [handlers](Self#handlers) for the handler's shape).
    pub fn handle<A, R, F, Fut, E>(
        &mut self,
        action_name: impl Into<String>,
        mut handler: F,
    ) -> Result<AiActionRegistration<'_>>
    where
        A: DeserializeOwned + Send + 'static,
        R: Serialize + Send + 'static,
        F: FnMut(A) -> Fut + Send + 'static,
        Fut: Future<Output = std::result::Result<R, E>> + Send + 'static,
        E: Into<BoxError> + 'static,
    {
        self.handle_with_request(action_name, move |_: AiAgentActionRequest, args: A| {
            handler(args)
        })
    }

    /// Port of `Handle<TArgs, TResult>(actionName, Func<AiAgentActionRequest, TArgs,
    /// Task<TResult>>)` and its synchronous twin: as [`handle`](Self::handle), with the
    /// request (its tool id, for example) as well as the arguments.
    pub fn handle_with_request<A, R, F, Fut, E>(
        &mut self,
        action_name: impl Into<String>,
        mut handler: F,
    ) -> Result<AiActionRegistration<'_>>
    where
        A: DeserializeOwned + Send + 'static,
        R: Serialize + Send + 'static,
        F: FnMut(AiAgentActionRequest, A) -> Fut + Send + 'static,
        Fut: Future<Output = std::result::Result<R, E>> + Send + 'static,
        E: Into<BoxError> + 'static,
    {
        let responder = self.responder.clone();
        self.add_action(
            action_name.into(),
            Box::new(move |request: AiAgentActionRequest| {
                let args = match parse_arguments::<A>(&request) {
                    Ok(args) => args,
                    Err(error) => {
                        return std::future::ready(Err(ActionFailure::Arguments(error))).boxed();
                    }
                };
                let tool_id = request.tool_id.clone();
                let future = handler(request, args);
                let responder = responder.clone();
                async move {
                    let result = future.await.map_err(|e| ActionFailure::Handler(e.into()))?;
                    // Port of the handler's `AddActionResponse(request.ToolId, result)`.
                    let content =
                        response_content(&tool_id, &result).map_err(ActionFailure::Response)?;
                    responder
                        .add_action_response(&tool_id, content)
                        .map_err(ActionFailure::Response)
                }
                .boxed()
            }),
        )
    }

    /// Port of `Handle<TResult>(actionName, Func<Task<TResult>>)` and `Handle(actionName,
    /// Func<object>)`: a handler for an action without arguments. The arguments aren't read.
    pub fn handle_without_arguments<R, F, Fut, E>(
        &mut self,
        action_name: impl Into<String>,
        mut handler: F,
    ) -> Result<AiActionRegistration<'_>>
    where
        R: Serialize + Send + 'static,
        F: FnMut() -> Fut + Send + 'static,
        Fut: Future<Output = std::result::Result<R, E>> + Send + 'static,
        E: Into<BoxError> + 'static,
    {
        // C# registers it with `string` arguments, which are passed on unparsed.
        self.handle_with_request(action_name, move |_: AiAgentActionRequest, _: String| {
            handler()
        })
    }

    /// Port of `Receive<TArgs>(actionName, Func<AiAgentActionRequest, TArgs, Task>)` and
    /// `Receive<TArgs>(actionName, Action<AiAgentActionRequest, TArgs>)`: when the model asks
    /// for the action `action_name`, `receiver` gets the request and its arguments (read as in
    /// [`handle`](Self::handle)) but sends no response itself.
    ///
    /// The response is added with an [`AiActionResponder`] the receiver keeps (then the run
    /// goes on), or after the run returns
    /// [`ActionRequired`](AiConversationResult::ActionRequired), with
    /// [`add_action_response`](Self::add_action_response) and another run. An `Err` is
    /// handled by the error strategy, as a handler's.
    ///
    /// Fails when the action already has a handler.
    pub fn receive<A, F, Fut, E>(
        &mut self,
        action_name: impl Into<String>,
        mut receiver: F,
    ) -> Result<AiActionRegistration<'_>>
    where
        A: DeserializeOwned + Send + 'static,
        F: FnMut(AiAgentActionRequest, A) -> Fut + Send + 'static,
        Fut: Future<Output = std::result::Result<(), E>> + Send + 'static,
        E: Into<BoxError> + 'static,
    {
        self.add_action(
            action_name.into(),
            Box::new(move |request: AiAgentActionRequest| {
                let args = match parse_arguments::<A>(&request) {
                    Ok(args) => args,
                    Err(error) => {
                        return std::future::ready(Err(ActionFailure::Arguments(error))).boxed();
                    }
                };
                let future = receiver(request, args);
                async move { future.await.map_err(|e| ActionFailure::Handler(e.into())) }.boxed()
            }),
        )
    }

    /// Port of `Receive(actionName, Func<AiAgentActionRequest, Task>)` and `Receive(actionName,
    /// Action<AiAgentActionRequest>)`: a receiver for an action without arguments. The
    /// arguments aren't read.
    pub fn receive_without_arguments<F, Fut, E>(
        &mut self,
        action_name: impl Into<String>,
        mut receiver: F,
    ) -> Result<AiActionRegistration<'_>>
    where
        F: FnMut(AiAgentActionRequest) -> Fut + Send + 'static,
        Fut: Future<Output = std::result::Result<(), E>> + Send + 'static,
        E: Into<BoxError> + 'static,
    {
        self.receive(action_name, move |request, _: String| receiver(request))
    }

    /// Port of the `OnUnhandledAction` event: `handler` runs for each action the model asks
    /// for that has no handler, and may answer it with the
    /// [`responder`](UnhandledActionEventArgs::responder). Without one, such an action stops
    /// the run with [`Error::InvalidOperation`]. An `Err` from `handler` stops the run with
    /// [`Error::Callback`].
    ///
    /// Replaces the handler set before (a C# event takes several, but only the last one's task
    /// is awaited).
    pub fn on_unhandled_action<F, Fut, E>(&mut self, mut handler: F)
    where
        F: FnMut(UnhandledActionEventArgs) -> Fut + Send + 'static,
        Fut: Future<Output = std::result::Result<(), E>> + Send + 'static,
        E: Into<BoxError> + 'static,
    {
        self.on_unhandled_action = Some(Box::new(move |args| {
            let future = handler(args);
            async move { future.await.map_err(Into::into) }.boxed()
        }));
    }

    /// Port of `AddAction`: registers an action's invocation.
    fn add_action(
        &mut self,
        action_name: String,
        invoke: Invocation,
    ) -> Result<AiActionRegistration<'_>> {
        match self.invocations.entry(action_name) {
            Entry::Occupied(entry) => Err(Error::invalid_operation(format!(
                "Action '{}' already exists.",
                entry.key()
            ))),
            Entry::Vacant(entry) => {
                let action = entry.insert(RegisteredAction {
                    strategy: AiHandleErrorStrategy::SendErrorsToModel,
                    invoke,
                });
                Ok(AiActionRegistration {
                    strategy: &mut action.strategy,
                })
            }
        }
    }

    /// Port of `RunAsync<TAnswer>()` (and of `RunAsync()`, which is `run::<String>()`): runs
    /// a turn of the conversation, with the handlers answering the model's actions, until the
    /// model answers or an action is left without a response.
    ///
    /// The answer's status is [`Done`](AiConversationResult::Done) when the model answered,
    /// or when there was nothing to send (no prompt, response or attachment since a finished
    /// turn; then no request is made). It is
    /// [`ActionRequired`](AiConversationResult::ActionRequired) when actions are waiting for
    /// responses ([`required_actions`](Self::required_actions)).
    ///
    /// For `T` = `String`, the turn asks for an answer without a schema, as
    /// [`run_with_schema`](Self::run_with_schema) with [`AiOutputOptions::no_schema`].
    pub async fn run<T>(&mut self) -> Result<AiAnswer<T>>
    where
        T: DeserializeOwned + Send + 'static,
    {
        self.dispatched_tool_ids.clear();
        if is_string::<T>() {
            return self.run_with_schema(AiOutputOptions::no_schema()).await;
        }
        self.run_turns(None, None).await
    }

    /// Port of `RunWithSchemaAsync<TAnswer>(AiOutputOptions)`: [`run`](Self::run) with the
    /// answer's shape set for this turn only, overriding the agent's.
    ///
    /// Fails, as C# does, when the options don't fit `T`: a `String` answer can't have an
    /// output schema or a sample object (its options get `no_schema`), and an answer of
    /// another type can't have `no_schema`.
    pub async fn run_with_schema<T>(
        &mut self,
        output_options: AiOutputOptions,
    ) -> Result<AiAnswer<T>>
    where
        T: DeserializeOwned + Send + 'static,
    {
        self.dispatched_tool_ids.clear();
        let output_options = validate_output_options::<T>(output_options)?;
        self.run_turns(None, Some(output_options)).await
    }

    /// Port of `RunWithSchemaAsync<TAnswer>(TAnswer sampleObject)`: [`run`](Self::run) with
    /// answers shaped like `sample` for this turn only (the server derives the JSON schema
    /// from it).
    pub async fn run_with_sample<T>(&mut self, sample: &T) -> Result<AiAnswer<T>>
    where
        T: Serialize + DeserializeOwned + Send + 'static,
    {
        let output_options = AiOutputOptions::with_sample_object(sample)?;
        self.run_with_schema(output_options).await
    }

    /// Port of `RunWithSchemaAsync<TAnswer>(string schema)`: [`run`](Self::run) with answers
    /// that follow the JSON schema `schema` for this turn only. Fails when it is empty or
    /// whitespace.
    pub async fn run_with_output_schema<T>(
        &mut self,
        schema: impl Into<String>,
    ) -> Result<AiAnswer<T>>
    where
        T: DeserializeOwned + Send + 'static,
    {
        let output_options = AiOutputOptions::with_output_schema(schema)?;
        self.run_with_schema(output_options).await
    }

    /// Port of `StreamAsync<TAnswer>(streamPropertyPath, streamedChunksCallback)` (with C#'s
    /// expression overload: `property_path` takes a [`FieldPath`]): [`run`](Self::run), with
    /// the answer's property `property_path` streamed to `on_chunk` as the model writes it.
    /// The answer still has the whole value. It should be a string property, ideally the first
    /// of the schema.
    ///
    /// `on_chunk` has the shape of
    /// [`RunConversationOperation::stream`](crate::documents::operations::ai::agents::RunConversationOperation::stream)'s
    /// callback: the response is read no further until its future completes, and an error
    /// stops the run with [`Error::Callback`].
    ///
    /// For `T` = `String` (C#'s `StreamAsync(callback)` is `stream::<String>("", callback)`),
    /// the whole answer is streamed, without a schema. For other types the path can't be
    /// empty (the Node.js and Java clients check this; C# leaves it to the server).
    ///
    /// Unlike [`run`](Self::run), it doesn't forget the tool calls earlier runs already
    /// handled, as in C#.
    pub async fn stream<T, F, Fut, E>(
        &mut self,
        property_path: impl Into<FieldPath>,
        on_chunk: F,
    ) -> Result<AiAnswer<T>>
    where
        T: DeserializeOwned + Send + 'static,
        F: FnMut(String) -> Fut + Send + 'static,
        Fut: Future<Output = std::result::Result<(), E>> + Send + 'static,
        E: Into<BoxError> + 'static,
    {
        let target = StreamTarget {
            property_path: property_path.into().into_string(),
            on_chunk: chunk_callback(on_chunk),
        };
        if is_string::<T>() {
            return self
                .stream_turns(target, AiOutputOptions::no_schema())
                .await;
        }
        require_stream_path(&target.property_path)?;
        self.run_turns(Some(target), None).await
    }

    /// Port of `StreamWithSchemaAsync<TAnswer>(streamPropertyPath, streamedChunksCallback,
    /// AiOutputOptions)`: [`stream`](Self::stream) with the answer's shape set for this turn
    /// only, checked against `T` as in [`run_with_schema`](Self::run_with_schema). The path
    /// may be empty only with `no_schema`.
    pub async fn stream_with_schema<T, F, Fut, E>(
        &mut self,
        property_path: impl Into<FieldPath>,
        output_options: AiOutputOptions,
        on_chunk: F,
    ) -> Result<AiAnswer<T>>
    where
        T: DeserializeOwned + Send + 'static,
        F: FnMut(String) -> Fut + Send + 'static,
        Fut: Future<Output = std::result::Result<(), E>> + Send + 'static,
        E: Into<BoxError> + 'static,
    {
        let target = StreamTarget {
            property_path: property_path.into().into_string(),
            on_chunk: chunk_callback(on_chunk),
        };
        self.stream_turns(target, output_options).await
    }

    /// Port of `StreamWithSchemaAsync<TAnswer>(streamPropertyPath, streamedChunksCallback,
    /// TAnswer sampleObject)`: [`stream`](Self::stream) with answers shaped like `sample` for
    /// this turn only.
    pub async fn stream_with_sample<T, F, Fut, E>(
        &mut self,
        property_path: impl Into<FieldPath>,
        sample: &T,
        on_chunk: F,
    ) -> Result<AiAnswer<T>>
    where
        T: Serialize + DeserializeOwned + Send + 'static,
        F: FnMut(String) -> Fut + Send + 'static,
        Fut: Future<Output = std::result::Result<(), E>> + Send + 'static,
        E: Into<BoxError> + 'static,
    {
        let output_options = AiOutputOptions::with_sample_object(sample)?;
        self.stream_with_schema(property_path, output_options, on_chunk)
            .await
    }

    /// The body of C#'s `StreamWithSchemaAsync`.
    async fn stream_turns<T>(
        &mut self,
        target: StreamTarget,
        output_options: AiOutputOptions,
    ) -> Result<AiAnswer<T>>
    where
        T: DeserializeOwned + Send + 'static,
    {
        let output_options = validate_output_options::<T>(output_options)?;
        if !output_options.no_schema {
            require_stream_path(&target.property_path)?;
        }
        self.run_turns(Some(target), Some(output_options)).await
    }

    /// C#'s loop around `RunAsyncInternal` and `HandleServerReplyAsync`.
    async fn run_turns<T>(
        &mut self,
        streaming: Option<StreamTarget>,
        output_options: Option<AiOutputOptions>,
    ) -> Result<AiAnswer<T>>
    where
        T: DeserializeOwned + Send + 'static,
    {
        loop {
            let answer = self
                .run_turn::<T>(streaming.clone(), output_options.clone())
                .await?;
            if self.handle_server_reply(answer.status).await? {
                return Ok(answer);
            }
        }
    }

    /// Port of `HandleServerReplyAsync`: runs the handlers of the actions the model asked for
    /// (each tool call once per run). `true` when the run is over: the model answered, or
    /// there is nothing to send back.
    async fn handle_server_reply(&mut self, status: AiConversationResult) -> Result<bool> {
        if status == AiConversationResult::Done {
            return Ok(true);
        }
        let requests = self.action_requests.clone().unwrap_or_default();
        if requests.is_empty() {
            return Err(Error::invalid_operation(format!(
                "There are no action requests to process, but Status was {status:?}, should \
                 not be possible."
            )));
        }
        for action in requests {
            if !self.dispatched_tool_ids.insert(action.tool_id.clone()) {
                continue;
            }
            if let Some(registered) = self.invocations.get_mut(&action.name) {
                // Errors are handled by the action's strategy.
                let strategy = registered.strategy;
                let outcome = (registered.invoke)(action.clone()).await;
                if let Err(failure) = outcome {
                    self.on_action_failure(&action, strategy, failure)?;
                }
            } else if let Some(handler) = self.on_unhandled_action.as_mut() {
                let args = UnhandledActionEventArgs {
                    action: action.clone(),
                    responder: self.responder.clone(),
                };
                handler(args).await.map_err(|source| Error::Callback {
                    message: format!(
                        "The unhandled-action handler failed for the action '{}': {source}",
                        action.name
                    ),
                    source,
                })?;
            } else {
                return Err(Error::invalid_operation(format!(
                    "There is no action defined for action '{}' on agent '{}' ({}), but it was \
                     invoked by the model with: {}. Did you forget to call receive or handle? \
                     You can also handle unexpected action invocations using the \
                     on_unhandled_action event.",
                    action.name,
                    self.agent_id,
                    self.conversation_id.as_deref().unwrap_or_default(),
                    action.arguments
                )));
            }
        }
        // With nothing to tell the server but actions still pending, the caller handles them.
        Ok(self.responder.is_empty())
    }

    /// Port of `AiActionContext.Invoke`'s error handling.
    fn on_action_failure(
        &self,
        action: &AiAgentActionRequest,
        strategy: AiHandleErrorStrategy,
        failure: ActionFailure,
    ) -> Result<()> {
        match (failure, strategy) {
            (ActionFailure::Arguments(error), _) => Err(error),
            (ActionFailure::Handler(source), AiHandleErrorStrategy::SendErrorsToModel) => self
                .responder
                .add_action_response(&action.tool_id, error_message_for_llm(&*source)),
            (ActionFailure::Handler(source), AiHandleErrorStrategy::RaiseImmediately) => {
                Err(Error::Callback {
                    message: format!(
                        "The handler of the action '{}' failed: {source}",
                        action.name
                    ),
                    source,
                })
            }
            (ActionFailure::Response(error), AiHandleErrorStrategy::SendErrorsToModel) => self
                .responder
                .add_action_response(&action.tool_id, error_message_for_llm(&error)),
            (ActionFailure::Response(error), AiHandleErrorStrategy::RaiseImmediately) => Err(error),
        }
    }

    /// Port of `RunAsyncInternal`: sends one turn and takes the conversation's new state from
    /// its result.
    async fn run_turn<T>(
        &mut self,
        streaming: Option<StreamTarget>,
        output_options: Option<AiOutputOptions>,
    ) -> Result<AiAnswer<T>>
    where
        T: DeserializeOwned + Send + 'static,
    {
        // `None` before the first turn, which always goes to the server (to learn of pending
        // actions). After that, a finished turn with nothing new to say is the end.
        if self.action_requests.as_ref().is_some_and(Vec::is_empty)
            && self.prompt_parts.is_empty()
            && self.responder.is_empty()
            && self.attachment_commands.is_empty()
        {
            return Ok(AiAnswer::with_status(AiConversationResult::Done));
        }

        // As in C#, the operation is made before the turn's state is cleared, so invalid ids
        // keep it.
        let mut operation = RunConversationOperation::<T>::new(
            self.agent_id.clone(),
            self.conversation_id.clone().unwrap_or_default(),
        )?;
        // C# clears the prompt, responses, artificial actions and attachments after the turn,
        // whatever its outcome; they are taken here.
        //
        // C# always passes its list of attachment commands, empty or not, so every turn is a
        // multipart request.
        operation = operation
            .user_prompt(std::mem::take(&mut self.prompt_parts))
            .action_responses(self.responder.take())
            .artificial_actions(std::mem::take(&mut self.artificial_actions))
            .attachment_commands(std::mem::take(&mut self.attachment_commands))
            .cancel_pending_action_tools(self.cancel_pending_action_tools);
        if let Some(options) = &self.options {
            operation = operation.creation_options(options.clone());
        }
        if let Some(change_vector) = &self.change_vector {
            operation = operation.change_vector(change_vector.clone());
        }
        if let Some(output_options) = output_options {
            operation = operation.output_options(output_options);
        }
        if let Some(debug) = self.debug {
            operation = operation.debug(debug);
        }
        if let Some(target) = streaming {
            let on_chunk = target.on_chunk;
            operation = operation.stream(target.property_path, move |chunk: String| {
                let mut on_chunk = on_chunk.lock().unwrap_or_else(PoisonError::into_inner);
                (*on_chunk)(chunk)
            });
        }

        match self.send(operation).await {
            Ok(result) => {
                self.change_vector = result.change_vector.clone();
                self.conversation_id = result.conversation_id.clone();
                self.cancel_pending_action_tools = false;
                self.action_requests = Some(result.action_requests.clone());
                Ok(AiAnswer::from(result))
            }
            Err(error) => {
                // C# catches `ConcurrencyException` (and so its subclass
                // `ClusterTransactionConcurrencyException`).
                if let Error::Concurrency {
                    actual_change_vector,
                    ..
                }
                | Error::ClusterTransactionConcurrency {
                    actual_change_vector,
                    ..
                } = &error
                {
                    self.change_vector = actual_change_vector.clone();
                }
                Err(error)
            }
        }
    }

    /// Sends a turn with the store's maintenance executor (the unit tests' fake server when
    /// one is set).
    async fn send<T>(
        &mut self,
        operation: RunConversationOperation<T>,
    ) -> Result<ConversationResult<T>>
    where
        T: DeserializeOwned + Send + 'static,
    {
        #[cfg(test)]
        if let Some(server) = self.test_server.as_mut() {
            return send_to_test_server(server, operation).await;
        }
        self.operations.executor.send(operation).await
    }
}

/// The unit tests' stand-in for the server: answers each turn's request.
#[cfg(test)]
pub(crate) type TestServer =
    Box<dyn FnMut(&crate::http::RavenRequest) -> crate::http::RavenResponse + Send>;

#[cfg(test)]
impl AiConversation {
    /// Answers the turns with `server` instead of the store's executor.
    pub(crate) fn set_test_server(&mut self, server: TestServer) {
        self.test_server = Some(server);
    }
}

/// Runs a turn's command against the test server as the request executor would: builds the
/// request, and processes the response (an error status goes through the exception
/// dispatcher, as the executor's).
#[cfg(test)]
async fn send_to_test_server<T>(
    server: &mut TestServer,
    operation: RunConversationOperation<T>,
) -> Result<ConversationResult<T>>
where
    T: DeserializeOwned + Send + 'static,
{
    use crate::documents::conventions::DocumentConventions;
    use crate::documents::operations::MaintenanceOperation;
    use crate::http::{HttpCache, RavenCommand, ServerNode};

    let mut command = operation.get_command(&DocumentConventions::default())?;
    let request = command.create_request(&ServerNode::new("http://127.0.0.1:8080", "db"))?;
    let response = server(&request);
    let url = response.url().to_owned();
    if !response.status().is_success() {
        return Err(crate::exceptions::dispatcher::throw(response).await);
    }
    command
        .process_response(&HttpCache::new(1024), response, &url)
        .await?;
    Ok(command.into_result())
}

/// C#'s `ValidationMethods.AssertNotNullOrEmpty` for strings.
fn require_not_empty(value: &str, name: &str) -> Result<()> {
    if value.is_empty() {
        return Err(Error::invalid_argument(format!(
            "{name} cannot be null or empty"
        )));
    }
    Ok(())
}

/// The stream path check of the Node.js and Java clients.
fn require_stream_path(property_path: &str) -> Result<()> {
    if property_path.trim().is_empty() {
        return Err(Error::invalid_argument(
            "streamPropertyPath cannot be empty",
        ));
    }
    Ok(())
}

/// C#'s `typeof(TAnswer) == typeof(string)`.
fn is_string<T: 'static>() -> bool {
    TypeId::of::<T>() == TypeId::of::<String>()
}

/// C#'s `typeof(T).Name`: the type's name without its module path (generic types keep their
/// full name).
fn short_type_name<T>() -> &'static str {
    let name = std::any::type_name::<T>();
    if name.contains('<') {
        name
    } else {
        name.rsplit("::").next().unwrap_or(name)
    }
}

/// Port of `ValidateOutputOptions<TAnswer>`, with the Rust names of the answer type and the
/// option.
///
/// C#'s last check, that a sample object is a `TAnswer`, needs the sample's type, which
/// [`AiOutputOptions`] doesn't keep (it holds the sample as JSON); the typed form,
/// [`AiConversation::run_with_sample`], takes a `&T`.
fn validate_output_options<T: 'static>(mut options: AiOutputOptions) -> Result<AiOutputOptions> {
    if is_string::<T>() {
        if options.output_schema().is_some() || options.sample_object().is_some() {
            return Err(Error::invalid_operation(
                "When the answer type is a raw String you cannot set an output schema, because \
                 the model is expected to return just a string, with no structure. You can \
                 either set no_schema to true, or remove the output schema and sample object.",
            ));
        }
        options.no_schema = true;
    } else if options.no_schema {
        return Err(Error::invalid_operation(format!(
            "When no_schema is set to true, the answer type cannot be a structured type like \
             '{}'. You can either set no_schema to false, or change the answer type to String.",
            short_type_name::<T>()
        )));
    }
    Ok(options)
}

/// Port of `AiActionContext.ExecuteAsync`'s argument reading: a `string` gets the raw
/// arguments, any other type is read from their JSON.
fn parse_arguments<A: DeserializeOwned + 'static>(request: &AiAgentActionRequest) -> Result<A> {
    if TypeId::of::<A>() == TypeId::of::<String>() {
        let raw: Box<dyn Any> = Box::new(request.arguments.clone());
        if let Ok(arguments) = raw.downcast::<A>() {
            return Ok(*arguments);
        }
    }
    serde_json::from_str(&request.arguments).map_err(|e| {
        Error::deserialization(
            &format!(
                "the arguments of the action '{}' (tool call '{}')",
                request.name, request.tool_id
            ),
            e,
        )
    })
}

/// The response a handler's result makes: C#'s generic `AddActionResponse` sends a `string`
/// as it is and serializes anything else.
fn response_content<R: Serialize + 'static>(tool_id: &str, result: &R) -> Result<String> {
    let any: &dyn Any = result;
    if let Some(text) = any.downcast_ref::<String>() {
        return Ok(text.clone());
    }
    if let Some(text) = any.downcast_ref::<&'static str>() {
        return Ok((*text).to_owned());
    }
    serialize_response(tool_id, result)
}

/// Port of `SerializeToJson`, with C#'s check for a `null` response.
fn serialize_response<R: Serialize + ?Sized>(tool_id: &str, response: &R) -> Result<String> {
    let json = serde_json::to_string(response)
        .map_err(|e| Error::serialization(&format!("the action response for '{tool_id}'"), e))?;
    if json == "null" {
        return Err(Error::invalid_argument(format!(
            "Action response for '{tool_id}' cannot be null. (Parameter 'actionResponse')"
        )));
    }
    Ok(json)
}

/// Port of `AiActionContext.CreateErrorMessageForLlm`: the error and each of its sources on a
/// line of its own, indented two more spaces each. C# starts each line with the exception's
/// type name; Rust errors have no name to show, so a line is the error's message.
fn error_message_for_llm(error: &(dyn std::error::Error + 'static)) -> String {
    let mut message = String::new();
    let mut current = Some(error);
    let mut indent = 0;
    while let Some(error) = current {
        if indent > 0 {
            message.push('\n');
        }
        for _ in 0..indent {
            message.push_str("  ");
        }
        message.push_str(&error.to_string());
        current = error.source();
        indent += 1;
    }
    message
}

/// Shares a chunk callback between the turns of a run.
fn chunk_callback<F, Fut, E>(mut on_chunk: F) -> ChunkCallback
where
    F: FnMut(String) -> Fut + Send + 'static,
    Fut: Future<Output = std::result::Result<(), E>> + Send + 'static,
    E: Into<BoxError> + 'static,
{
    Arc::new(Mutex::new(move |chunk: String| -> CallbackFuture {
        let future = on_chunk(chunk);
        async move { future.await.map_err(Into::into) }.boxed()
    }))
}

#[cfg(test)]
mod tests;
