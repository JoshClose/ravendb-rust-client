//! Port of `Raven.Client.Documents.AI` (7.2): [`AiOperations`], the store's helpers for AI
//! agents (`store.AI` in C#); [`AiConversation`], a conversation with an agent that keeps its
//! state between turns and runs the model's actions with handlers; and the data of a
//! conversation turn: the prompt's parts ([`ContentPart`]), the conversation's parameters
//! ([`AiConversationCreationOptions`]), the shape of the answer ([`AiOutputOptions`]) and the
//! answer itself ([`AiAnswer`], [`AiConversationResult`]).
//!
//! A conversation is opened with [`AiOperations::conversation`]. Each of its turns is a
//! [`RunConversationOperation`](crate::documents::operations::ai::agents::RunConversationOperation),
//! which can also be sent on its own.

mod answer;
mod content_part;
mod conversation;
mod creation_options;
mod output_options;

pub use answer::{AiAnswer, AiConversationResult};
pub use content_part::{ContentPart, TextPart};
pub use conversation::{
    AiActionRegistration, AiActionResponder, AiConversation, AiHandleErrorStrategy,
    UnhandledActionEventArgs,
};
pub use creation_options::{
    AiConversationCreationOptions, AiConversationParameter, AiConversationParameterOptions,
};
pub use output_options::AiOutputOptions;

use crate::documents::DocumentStore;
use crate::documents::operations::MaintenanceOperationExecutor;
use crate::documents::operations::ai::agents::{
    AddOrUpdateAiAgentOperation, AiAgentConfiguration, AiAgentConfigurationResult,
    AiConversationMessagesResult, DeleteAiAgentOperation, GetAiAgentsOperation,
    GetAiAgentsResponse, GetConversationMessagesOperation, GetConversationMessagesOptions,
};
use crate::exceptions::Result;
use serde::Serialize;

impl DocumentStore {
    /// Port of `AI`: helpers that create, read and delete the AI agents of the store's
    /// database, and hold conversations with them.
    pub fn ai(&self) -> AiOperations {
        AiOperations::new(self)
    }
}

/// Port of `AiOperations` (`Raven.Client/Documents/AI/AiOperations.cs`): shortcuts for the AI
/// agent operations of one database.
///
/// ```no_run
/// use ravendb_client::documents::operations::ai::agents::AiAgentConfiguration;
/// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// let mut agent = AiAgentConfiguration::new("Support", "open-ai", "You answer questions.");
/// agent.sample_object = Some(r#"{"Answer": "text"}"#.to_owned());
/// let created = store.ai().create_agent(agent).await?;
/// let identifier = created.identifier.unwrap();
/// let agent = store.ai().agent(&identifier).await?;
/// assert!(agent.is_some());
/// store.ai().delete_agent(&identifier).await?;
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone)]
pub struct AiOperations {
    store: DocumentStore,
    database: Option<String>,
    executor: MaintenanceOperationExecutor,
}

impl AiOperations {
    /// Port of `AiOperations(store)`: the helpers for the store's database.
    pub fn new(store: &DocumentStore) -> Self {
        Self {
            store: store.clone(),
            database: store.database().map(str::to_owned),
            executor: store.maintenance(),
        }
    }

    /// Port of `ForDatabase`: the same helpers for another database (the same instance when
    /// the name matches, ignoring case).
    pub fn for_database(&self, database: &str) -> Self {
        if self
            .database
            .as_deref()
            .is_some_and(|d| d.eq_ignore_ascii_case(database))
        {
            return self.clone();
        }
        Self {
            store: self.store.clone(),
            database: Some(database.to_owned()),
            executor: self.store.maintenance().for_database(database),
        }
    }

    /// Port of `CreateAgentAsync(configuration)`: creates or updates an agent. It needs a
    /// sample object or an output schema.
    pub async fn create_agent(
        &self,
        configuration: AiAgentConfiguration,
    ) -> Result<AiAgentConfigurationResult> {
        self.executor
            .send(AddOrUpdateAiAgentOperation::new(configuration))
            .await
    }

    /// Port of `CreateAgentAsync<TSchema>(configuration, sampleObject)`: creates or updates an
    /// agent whose answers look like `sample` (serialized as its sample object).
    pub async fn create_agent_with_sample<T: Serialize>(
        &self,
        configuration: AiAgentConfiguration,
        sample: &T,
    ) -> Result<AiAgentConfigurationResult> {
        let operation = AddOrUpdateAiAgentOperation::new(configuration).with_sample(sample)?;
        self.executor.send(operation).await
    }

    /// Port of `DeleteAgentAsync`.
    pub async fn delete_agent(&self, agent_id: &str) -> Result<AiAgentConfigurationResult> {
        self.executor
            .send(DeleteAiAgentOperation::new(agent_id)?)
            .await
    }

    /// Port of `GetAgentAsync`: the agent `agent_id`. The server answers an error when there
    /// is no such agent; `None` when the answer lists none.
    pub async fn agent(&self, agent_id: &str) -> Result<Option<AiAgentConfiguration>> {
        let response = self
            .executor
            .send(GetAiAgentsOperation::by_identifier(agent_id)?)
            .await?;
        Ok(response.ai_agents.into_iter().next())
    }

    /// Port of `GetAgentsAsync`: every agent of the database.
    pub async fn agents(&self) -> Result<GetAiAgentsResponse> {
        self.executor.send(GetAiAgentsOperation::new()).await
    }

    /// Port of `Conversation(agentId, conversationId, creationOptions, changeVector)`: a
    /// conversation with the agent `agent_id`. No request is made until its first turn.
    ///
    /// A `conversation_id` ending with `/` or `|` starts a new conversation, which the server
    /// names (with `|`, from the collection's identity: `chats/1`, `chats/2`, ...); any other
    /// id continues the conversation with that id, or starts one with it. `creation_options` are the
    /// conversation's parameters and expiration (the defaults when `None`), sent with every
    /// turn. `change_vector` is the conversation document's expected change vector, for
    /// optimistic concurrency.
    ///
    /// Fails, as C# throws, when either id is empty.
    ///
    /// ```no_run
    /// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
    /// let mut chat = store.ai().conversation("support", "chats/", None, None)?;
    /// chat.set_user_prompt("Hello!")?;
    /// let answer = chat.run::<serde_json::Value>().await?;
    /// let id = chat.id()?.to_owned();
    ///
    /// // Later, from anywhere: the same conversation.
    /// let mut chat = store.ai().conversation("support", id, None, None)?;
    /// # Ok(()) }
    /// ```
    pub fn conversation(
        &self,
        agent_id: impl Into<String>,
        conversation_id: impl Into<String>,
        creation_options: Option<AiConversationCreationOptions>,
        change_vector: Option<&str>,
    ) -> Result<AiConversation> {
        AiConversation::new(
            self.clone(),
            agent_id.into(),
            conversation_id.into(),
            creation_options,
            change_vector.map(str::to_owned),
        )
    }

    /// Port of `GetConversationMessagesAsync(conversationId)`: the messages of the
    /// conversation `conversation_id`, every one of them, at the
    /// [`Simple`](crate::documents::operations::ai::agents::AiConversationDetailLevel::Simple)
    /// level. `None` when there is no such conversation. Fails when the id is empty.
    pub async fn conversation_messages(
        &self,
        conversation_id: impl Into<String>,
    ) -> Result<Option<AiConversationMessagesResult>> {
        self.executor
            .send(GetConversationMessagesOperation::new(conversation_id)?)
            .await
    }

    /// Port of `GetConversationMessagesAsync(GetConversationMessagesOptions)`: a page of a
    /// conversation's messages, chosen by `options` (before or after a message, how many, how
    /// detailed). `None` when there is no such conversation. Fails as
    /// [`GetConversationMessagesOperation::with_options`] does.
    ///
    /// ```no_run
    /// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
    /// use ravendb_client::documents::operations::ai::agents::{
    ///     AiConversationDetailLevel, GetConversationMessagesOptions,
    /// };
    ///
    /// let options = GetConversationMessagesOptions::new("chats/1-A")
    ///     .page_size(20)
    ///     .detail_level(AiConversationDetailLevel::Detailed);
    /// if let Some(page) = store.ai().conversation_messages_with_options(options).await? {
    ///     for message in &page.messages {
    ///         println!("{}: {}", message.role, message.content.as_deref().unwrap_or(""));
    ///     }
    /// }
    /// # Ok(()) }
    /// ```
    pub async fn conversation_messages_with_options(
        &self,
        options: GetConversationMessagesOptions,
    ) -> Result<Option<AiConversationMessagesResult>> {
        self.executor
            .send(GetConversationMessagesOperation::with_options(options)?)
            .await
    }
}
