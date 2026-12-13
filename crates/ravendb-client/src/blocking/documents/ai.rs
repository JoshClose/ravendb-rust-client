//! The blocking form of [`crate::documents::ai`] (RavenDB 7.2): [`AiOperations`], the store's
//! AI agent helpers, and [`AiConversation`], a conversation with an agent.
//!
//! A conversation's action handlers are plain closures. Each call runs on a thread of its own,
//! outside the store's runtime, so a handler can use the blocking API (open a session, load,
//! query). The streamed chunk callbacks run inside the runtime, between reads of the response:
//! they must not call the blocking API.
//!
//! The data types (answers, options, action requests, the responder) are the async API's,
//! from [`crate::documents::ai`] and
//! [`crate::documents::operations::ai::agents`].

use crate::blocking::runtime::Runtime;
use crate::documents::ai::{
    AiActionRegistration, AiActionResponder, AiAnswer, AiConversation as AsyncAiConversation,
    AiConversationCreationOptions, AiOperations as AsyncAiOperations, AiOutputOptions,
    UnhandledActionEventArgs,
};
use crate::documents::operations::ai::agents::{
    AiAgentActionRequest, AiAgentConfiguration, AiAgentConfigurationResult,
    AiConversationMessagesResult, GetAiAgentsResponse, GetConversationMessagesOptions,
};
use crate::documents::operations::attachments::AttachmentContent;
use crate::documents::queries::FieldPath;
use crate::exceptions::{BoxError, Result};
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::any::Any;
use std::fmt;
use std::future::Future;
use std::panic::{self, AssertUnwindSafe};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use tokio::sync::oneshot;

/// The blocking form of [`crate::documents::ai::AiOperations`]: from
/// [`DocumentStore::ai`](crate::blocking::DocumentStore::ai).
///
/// ```no_run
/// use ravendb_client::documents::operations::ai::agents::AiAgentConfiguration;
/// # fn demo(store: ravendb_client::blocking::DocumentStore) -> ravendb_client::Result<()> {
/// let mut agent = AiAgentConfiguration::new("Support", "open-ai", "You answer questions.");
/// agent.sample_object = Some(r#"{"Answer": "text"}"#.to_owned());
/// let created = store.ai().create_agent(agent)?;
/// let identifier = created.identifier.unwrap();
/// assert!(store.ai().agent(&identifier)?.is_some());
/// store.ai().delete_agent(&identifier)?;
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone)]
pub struct AiOperations {
    inner: AsyncAiOperations,
    runtime: Runtime,
}

impl AiOperations {
    pub(crate) fn new(inner: AsyncAiOperations, runtime: Runtime) -> Self {
        Self { inner, runtime }
    }

    /// The async helpers this one wraps.
    pub fn as_async(&self) -> &AsyncAiOperations {
        &self.inner
    }

    /// Same as [`for_database`](AsyncAiOperations::for_database) in the async API.
    pub fn for_database(&self, database: &str) -> Self {
        Self::new(self.inner.for_database(database), self.runtime.clone())
    }

    /// Same as [`create_agent`](AsyncAiOperations::create_agent) in the async API.
    pub fn create_agent(
        &self,
        configuration: AiAgentConfiguration,
    ) -> Result<AiAgentConfigurationResult> {
        self.runtime
            .block_on(self.inner.create_agent(configuration))
    }

    /// Same as [`create_agent_with_sample`](AsyncAiOperations::create_agent_with_sample) in
    /// the async API.
    pub fn create_agent_with_sample<T: Serialize>(
        &self,
        configuration: AiAgentConfiguration,
        sample: &T,
    ) -> Result<AiAgentConfigurationResult> {
        self.runtime
            .block_on(self.inner.create_agent_with_sample(configuration, sample))
    }

    /// Same as [`delete_agent`](AsyncAiOperations::delete_agent) in the async API.
    pub fn delete_agent(&self, agent_id: &str) -> Result<AiAgentConfigurationResult> {
        self.runtime.block_on(self.inner.delete_agent(agent_id))
    }

    /// Same as [`agent`](AsyncAiOperations::agent) in the async API.
    pub fn agent(&self, agent_id: &str) -> Result<Option<AiAgentConfiguration>> {
        self.runtime.block_on(self.inner.agent(agent_id))
    }

    /// Same as [`agents`](AsyncAiOperations::agents) in the async API.
    pub fn agents(&self) -> Result<GetAiAgentsResponse> {
        self.runtime.block_on(self.inner.agents())
    }

    /// Same as [`conversation`](AsyncAiOperations::conversation) in the async API: a
    /// conversation with the agent `agent_id`.
    pub fn conversation(
        &self,
        agent_id: impl Into<String>,
        conversation_id: impl Into<String>,
        creation_options: Option<AiConversationCreationOptions>,
        change_vector: Option<&str>,
    ) -> Result<AiConversation> {
        let inner =
            self.inner
                .conversation(agent_id, conversation_id, creation_options, change_vector)?;
        Ok(AiConversation::new(inner, self.runtime.clone()))
    }

    /// Same as [`conversation_messages`](AsyncAiOperations::conversation_messages) in the
    /// async API.
    pub fn conversation_messages(
        &self,
        conversation_id: impl Into<String>,
    ) -> Result<Option<AiConversationMessagesResult>> {
        self.runtime
            .block_on(self.inner.conversation_messages(conversation_id))
    }

    /// Same as
    /// [`conversation_messages_with_options`](AsyncAiOperations::conversation_messages_with_options)
    /// in the async API.
    pub fn conversation_messages_with_options(
        &self,
        options: GetConversationMessagesOptions,
    ) -> Result<Option<AiConversationMessagesResult>> {
        self.runtime
            .block_on(self.inner.conversation_messages_with_options(options))
    }
}

/// The blocking form of [`crate::documents::ai::AiConversation`]: a conversation with an AI
/// agent, from [`AiOperations::conversation`].
///
/// Its handlers are synchronous closures that return `Result<_, E>`. Each call runs on a
/// thread of its own, outside the store's runtime, so a handler may use the blocking API; a
/// panic in a handler is treated as its error. The streamed chunk callbacks run inside the
/// runtime and must not call the blocking API.
///
/// ```no_run
/// # fn demo(store: ravendb_client::blocking::DocumentStore) -> ravendb_client::Result<()> {
/// use ravendb_client::documents::ai::AiConversationResult;
///
/// #[derive(serde::Deserialize)]
/// struct OrderArgs {
///     #[serde(rename = "OrderId")]
///     order_id: String,
/// }
///
/// let mut chat = store.ai().conversation("support", "chats/", None, None)?;
/// let lookup = store.clone();
/// chat.handle("GetOrderStatus", move |args: OrderArgs| {
///     let mut session = lookup.open_session()?;
///     let order = session.load::<serde_json::Value>(&args.order_id).wait()?;
///     Ok::<_, ravendb_client::Error>(order.map(|o| o.get()["Status"].clone()))
/// })?;
/// chat.set_user_prompt("Where is my order orders/1-A?")?;
/// let answer = chat.run::<serde_json::Value>()?;
/// assert_eq!(answer.status, AiConversationResult::Done);
/// # Ok(()) }
/// ```
pub struct AiConversation {
    inner: AsyncAiConversation,
    runtime: Runtime,
}

impl fmt::Debug for AiConversation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.inner, f)
    }
}

impl AiConversation {
    fn new(inner: AsyncAiConversation, runtime: Runtime) -> Self {
        Self { inner, runtime }
    }

    /// The async conversation this one wraps.
    pub fn as_async(&self) -> &AsyncAiConversation {
        &self.inner
    }

    /// The async conversation this one wraps, to change it.
    pub fn as_async_mut(&mut self) -> &mut AsyncAiConversation {
        &mut self.inner
    }

    /// Same as [`debug`](AsyncAiConversation::debug) in the async API.
    #[must_use]
    pub fn debug(self, debug: bool) -> Self {
        Self::new(self.inner.debug(debug), self.runtime)
    }

    /// Same as [`cancel_pending_action_tools`](AsyncAiConversation::cancel_pending_action_tools)
    /// in the async API.
    #[must_use]
    pub fn cancel_pending_action_tools(self, cancel: bool) -> Self {
        Self::new(self.inner.cancel_pending_action_tools(cancel), self.runtime)
    }

    /// Same as [`id`](AsyncAiConversation::id) in the async API.
    pub fn id(&self) -> Result<&str> {
        self.inner.id()
    }

    /// Same as [`change_vector`](AsyncAiConversation::change_vector) in the async API.
    pub fn change_vector(&self) -> Option<&str> {
        self.inner.change_vector()
    }

    /// Same as [`required_actions`](AsyncAiConversation::required_actions) in the async API.
    pub fn required_actions(&self) -> Result<&[AiAgentActionRequest]> {
        self.inner.required_actions()
    }

    /// Same as [`responder`](AsyncAiConversation::responder) in the async API.
    pub fn responder(&self) -> AiActionResponder {
        self.inner.responder()
    }

    /// Same as [`add_action_response`](AsyncAiConversation::add_action_response) in the async
    /// API.
    pub fn add_action_response(
        &mut self,
        tool_id: &str,
        response: impl Into<String>,
    ) -> Result<()> {
        self.inner.add_action_response(tool_id, response)
    }

    /// Same as [`add_action_response_json`](AsyncAiConversation::add_action_response_json) in
    /// the async API.
    pub fn add_action_response_json<R: Serialize + ?Sized>(
        &mut self,
        tool_id: &str,
        response: &R,
    ) -> Result<()> {
        self.inner.add_action_response_json(tool_id, response)
    }

    /// Same as
    /// [`add_artificial_action_with_response`](AsyncAiConversation::add_artificial_action_with_response)
    /// in the async API.
    pub fn add_artificial_action_with_response(
        &mut self,
        tool_id: &str,
        response: impl Into<String>,
    ) -> Result<()> {
        self.inner
            .add_artificial_action_with_response(tool_id, response)
    }

    /// Same as
    /// [`add_artificial_action_with_response_json`](AsyncAiConversation::add_artificial_action_with_response_json)
    /// in the async API.
    pub fn add_artificial_action_with_response_json<R: Serialize + ?Sized>(
        &mut self,
        tool_id: &str,
        response: &R,
    ) -> Result<()> {
        self.inner
            .add_artificial_action_with_response_json(tool_id, response)
    }

    /// Same as [`set_user_prompt`](AsyncAiConversation::set_user_prompt) in the async API.
    pub fn set_user_prompt(&mut self, prompt: impl Into<String>) -> Result<()> {
        self.inner.set_user_prompt(prompt)
    }

    /// Same as [`add_user_prompt`](AsyncAiConversation::add_user_prompt) in the async API.
    pub fn add_user_prompt<P: Into<String>>(
        &mut self,
        prompts: impl IntoIterator<Item = P>,
    ) -> Result<()> {
        self.inner.add_user_prompt(prompts)
    }

    /// Same as [`add_attachment`](AsyncAiConversation::add_attachment) in the async API.
    pub fn add_attachment(
        &mut self,
        name: impl Into<String>,
        content: impl Into<AttachmentContent>,
        content_type: &str,
    ) -> Result<()> {
        self.inner.add_attachment(name, content, content_type)
    }

    /// Same as [`copy_attachment_from`](AsyncAiConversation::copy_attachment_from) in the
    /// async API.
    pub fn copy_attachment_from(
        &mut self,
        source_document_id: &str,
        file_name: &str,
    ) -> Result<()> {
        self.inner
            .copy_attachment_from(source_document_id, file_name)
    }

    /// The blocking form of [`handle`](AsyncAiConversation::handle): `handler` gets the
    /// action's arguments and returns its response, on a thread of its own.
    pub fn handle<A, R, F, E>(
        &mut self,
        action_name: impl Into<String>,
        handler: F,
    ) -> Result<AiActionRegistration<'_>>
    where
        A: DeserializeOwned + Send + 'static,
        R: Serialize + Send + 'static,
        F: FnMut(A) -> std::result::Result<R, E> + Send + 'static,
        E: Into<BoxError> + 'static,
    {
        let handler = shared(handler);
        self.inner.handle(action_name, move |args: A| {
            let handler = Arc::clone(&handler);
            on_thread(move || lock(&handler)(args).map_err(Into::into))
        })
    }

    /// The blocking form of [`handle_with_request`](AsyncAiConversation::handle_with_request).
    pub fn handle_with_request<A, R, F, E>(
        &mut self,
        action_name: impl Into<String>,
        handler: F,
    ) -> Result<AiActionRegistration<'_>>
    where
        A: DeserializeOwned + Send + 'static,
        R: Serialize + Send + 'static,
        F: FnMut(AiAgentActionRequest, A) -> std::result::Result<R, E> + Send + 'static,
        E: Into<BoxError> + 'static,
    {
        let handler = shared(handler);
        self.inner.handle_with_request(
            action_name,
            move |request: AiAgentActionRequest, args: A| {
                let handler = Arc::clone(&handler);
                on_thread(move || lock(&handler)(request, args).map_err(Into::into))
            },
        )
    }

    /// The blocking form of
    /// [`handle_without_arguments`](AsyncAiConversation::handle_without_arguments).
    pub fn handle_without_arguments<R, F, E>(
        &mut self,
        action_name: impl Into<String>,
        handler: F,
    ) -> Result<AiActionRegistration<'_>>
    where
        R: Serialize + Send + 'static,
        F: FnMut() -> std::result::Result<R, E> + Send + 'static,
        E: Into<BoxError> + 'static,
    {
        let handler = shared(handler);
        self.inner.handle_without_arguments(action_name, move || {
            let handler = Arc::clone(&handler);
            on_thread(move || lock(&handler)().map_err(Into::into))
        })
    }

    /// The blocking form of [`receive`](AsyncAiConversation::receive): `receiver` gets the
    /// request and its arguments, on a thread of its own, and sends no response itself.
    pub fn receive<A, F, E>(
        &mut self,
        action_name: impl Into<String>,
        receiver: F,
    ) -> Result<AiActionRegistration<'_>>
    where
        A: DeserializeOwned + Send + 'static,
        F: FnMut(AiAgentActionRequest, A) -> std::result::Result<(), E> + Send + 'static,
        E: Into<BoxError> + 'static,
    {
        let receiver = shared(receiver);
        self.inner.receive(
            action_name,
            move |request: AiAgentActionRequest, args: A| {
                let receiver = Arc::clone(&receiver);
                on_thread(move || lock(&receiver)(request, args).map_err(Into::into))
            },
        )
    }

    /// The blocking form of
    /// [`receive_without_arguments`](AsyncAiConversation::receive_without_arguments).
    pub fn receive_without_arguments<F, E>(
        &mut self,
        action_name: impl Into<String>,
        receiver: F,
    ) -> Result<AiActionRegistration<'_>>
    where
        F: FnMut(AiAgentActionRequest) -> std::result::Result<(), E> + Send + 'static,
        E: Into<BoxError> + 'static,
    {
        let receiver = shared(receiver);
        self.inner
            .receive_without_arguments(action_name, move |request: AiAgentActionRequest| {
                let receiver = Arc::clone(&receiver);
                on_thread(move || lock(&receiver)(request).map_err(Into::into))
            })
    }

    /// The blocking form of [`on_unhandled_action`](AsyncAiConversation::on_unhandled_action):
    /// `handler` runs on a thread of its own, like the action handlers.
    pub fn on_unhandled_action<F, E>(&mut self, handler: F)
    where
        F: FnMut(UnhandledActionEventArgs) -> std::result::Result<(), E> + Send + 'static,
        E: Into<BoxError> + 'static,
    {
        let handler = shared(handler);
        self.inner
            .on_unhandled_action(move |args: UnhandledActionEventArgs| {
                let handler = Arc::clone(&handler);
                on_thread(move || lock(&handler)(args).map_err(Into::into))
            });
    }

    /// Same as [`run`](AsyncAiConversation::run) in the async API.
    pub fn run<T>(&mut self) -> Result<AiAnswer<T>>
    where
        T: DeserializeOwned + Send + 'static,
    {
        self.runtime.block_on(self.inner.run::<T>())
    }

    /// Same as [`run_with_schema`](AsyncAiConversation::run_with_schema) in the async API.
    pub fn run_with_schema<T>(&mut self, output_options: AiOutputOptions) -> Result<AiAnswer<T>>
    where
        T: DeserializeOwned + Send + 'static,
    {
        self.runtime
            .block_on(self.inner.run_with_schema::<T>(output_options))
    }

    /// Same as [`run_with_sample`](AsyncAiConversation::run_with_sample) in the async API.
    pub fn run_with_sample<T>(&mut self, sample: &T) -> Result<AiAnswer<T>>
    where
        T: Serialize + DeserializeOwned + Send + 'static,
    {
        self.runtime.block_on(self.inner.run_with_sample(sample))
    }

    /// Same as [`run_with_output_schema`](AsyncAiConversation::run_with_output_schema) in the
    /// async API.
    pub fn run_with_output_schema<T>(&mut self, schema: impl Into<String>) -> Result<AiAnswer<T>>
    where
        T: DeserializeOwned + Send + 'static,
    {
        self.runtime
            .block_on(self.inner.run_with_output_schema::<T>(schema))
    }

    /// The blocking form of [`stream`](AsyncAiConversation::stream): `on_chunk` gets the
    /// streamed property's chunks. It runs inside the store's runtime, so it must not call the
    /// blocking API.
    pub fn stream<T, F, E>(
        &mut self,
        property_path: impl Into<FieldPath>,
        on_chunk: F,
    ) -> Result<AiAnswer<T>>
    where
        T: DeserializeOwned + Send + 'static,
        F: FnMut(String) -> std::result::Result<(), E> + Send + 'static,
        E: Into<BoxError> + 'static,
    {
        self.runtime.block_on(
            self.inner
                .stream::<T, _, _, _>(property_path, chunk_callback(on_chunk)),
        )
    }

    /// The blocking form of [`stream_with_schema`](AsyncAiConversation::stream_with_schema);
    /// `on_chunk` must not call the blocking API.
    pub fn stream_with_schema<T, F, E>(
        &mut self,
        property_path: impl Into<FieldPath>,
        output_options: AiOutputOptions,
        on_chunk: F,
    ) -> Result<AiAnswer<T>>
    where
        T: DeserializeOwned + Send + 'static,
        F: FnMut(String) -> std::result::Result<(), E> + Send + 'static,
        E: Into<BoxError> + 'static,
    {
        self.runtime
            .block_on(self.inner.stream_with_schema::<T, _, _, _>(
                property_path,
                output_options,
                chunk_callback(on_chunk),
            ))
    }

    /// The blocking form of [`stream_with_sample`](AsyncAiConversation::stream_with_sample);
    /// `on_chunk` must not call the blocking API.
    pub fn stream_with_sample<T, F, E>(
        &mut self,
        property_path: impl Into<FieldPath>,
        sample: &T,
        on_chunk: F,
    ) -> Result<AiAnswer<T>>
    where
        T: Serialize + DeserializeOwned + Send + 'static,
        F: FnMut(String) -> std::result::Result<(), E> + Send + 'static,
        E: Into<BoxError> + 'static,
    {
        self.runtime.block_on(self.inner.stream_with_sample(
            property_path,
            sample,
            chunk_callback(on_chunk),
        ))
    }
}

/// A synchronous handler shared by its calls (each on its own thread).
fn shared<F>(handler: F) -> Arc<Mutex<F>> {
    Arc::new(Mutex::new(handler))
}

/// Locks a handler; a handler that panicked before is still usable.
fn lock<F>(handler: &Mutex<F>) -> std::sync::MutexGuard<'_, F> {
    handler.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Runs `f` on a new thread, outside the store's runtime (so it may use the blocking API),
/// and completes with its result. A panic becomes an error.
fn on_thread<R, F>(f: F) -> impl Future<Output = std::result::Result<R, BoxError>> + Send + 'static
where
    R: Send + 'static,
    F: FnOnce() -> std::result::Result<R, BoxError> + Send + 'static,
{
    let (reply, response) = oneshot::channel();
    let started = thread::Builder::new()
        .name("ravendb-ai-action".to_owned())
        .spawn(move || {
            let result = panic::catch_unwind(AssertUnwindSafe(f))
                .unwrap_or_else(|panic| Err(panic_error(panic.as_ref())));
            let _ = reply.send(result);
        });
    async move {
        if let Err(error) = started {
            return Err(format!("could not start the action handler's thread: {error}").into());
        }
        response
            .await
            .unwrap_or_else(|_| Err("the action handler's thread stopped".into()))
    }
}

/// The error a panicking handler reports.
fn panic_error(panic: &(dyn Any + Send)) -> BoxError {
    let message = panic
        .downcast_ref::<&str>()
        .map(|message| (*message).to_owned())
        .or_else(|| panic.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "a non-string payload".to_owned());
    format!("the action handler panicked: {message}").into()
}

/// A synchronous chunk callback as the async API's.
fn chunk_callback<F, E>(
    mut on_chunk: F,
) -> impl FnMut(String) -> std::future::Ready<std::result::Result<(), BoxError>> + Send + 'static
where
    F: FnMut(String) -> std::result::Result<(), E> + Send + 'static,
    E: Into<BoxError> + 'static,
{
    move |chunk| std::future::ready(on_chunk(chunk).map_err(Into::into))
}

#[cfg(test)]
mod tests;
