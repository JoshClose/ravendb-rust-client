//! The blocking form of [`crate::documents::ai`] (RavenDB 7.2): [`AiOperations`], the store's
//! AI agent helpers.

use crate::blocking::runtime::Runtime;
use crate::documents::ai::AiOperations as AsyncAiOperations;
use crate::documents::operations::ai::agents::{
    AiAgentConfiguration, AiAgentConfigurationResult, GetAiAgentsResponse,
};
use crate::exceptions::Result;
use serde::Serialize;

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
}
