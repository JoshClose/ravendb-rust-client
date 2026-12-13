//! Port of `Raven.Client.Documents.AI` (7.2): [`AiOperations`], the store's helpers for AI
//! agents (`store.AI` in C#), and the data of a conversation turn: the prompt's parts
//! ([`ContentPart`]), the conversation's parameters ([`AiConversationCreationOptions`]), the
//! shape of the answer ([`AiOutputOptions`]) and the answer itself ([`AiAnswer`],
//! [`AiConversationResult`]).
//!
//! A turn is sent with
//! [`RunConversationOperation`](crate::documents::operations::ai::agents::RunConversationOperation).
//!
//! Still to come: the stateful conversation (`AiConversation`, `IAiConversationOperations`)
//! and `AiOperations.Conversation` and `GetConversationMessages`.

mod answer;
mod content_part;
mod creation_options;
mod output_options;

pub use answer::{AiAnswer, AiConversationResult};
pub use content_part::{ContentPart, TextPart};
pub use creation_options::{
    AiConversationCreationOptions, AiConversationParameter, AiConversationParameterOptions,
};
pub use output_options::AiOutputOptions;

use crate::documents::DocumentStore;
use crate::documents::operations::MaintenanceOperationExecutor;
use crate::documents::operations::ai::agents::{
    AddOrUpdateAiAgentOperation, AiAgentConfiguration, AiAgentConfigurationResult,
    DeleteAiAgentOperation, GetAiAgentsOperation, GetAiAgentsResponse,
};
use crate::exceptions::Result;
use serde::Serialize;

impl DocumentStore {
    /// Port of `AI`: helpers that create, read and delete the AI agents of the store's
    /// database.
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
}
