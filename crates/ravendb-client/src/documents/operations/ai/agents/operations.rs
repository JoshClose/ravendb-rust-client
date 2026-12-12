//! Ports of the AI agent operations in `Raven.Client/Documents/Operations/AI/Agents`:
//! `AddOrUpdateAiAgentOperation`, `GetAiAgentsOperation` (with `GetAiAgentsResponse`),
//! `DeleteAiAgentOperation` and `AiAgentConfigurationResult`.

use super::AiAgentConfiguration;
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::MaintenanceOperation;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::server_node::null_as_default;
use crate::http::{RavenCommand, RavenRequest, RequestBody, ServerNode};
use crate::util::{RaftIdGenerator, escape_data_string};
use serde::{Deserialize, Serialize};

/// Port of `AiAgentConfigurationResult`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct AiAgentConfigurationResult {
    /// Port of `Identifier`: the agent's (generated from the name when none was given).
    pub identifier: Option<String>,
    /// Port of `RaftCommandIndex`.
    pub raft_command_index: i64,
}

/// Port of `GetAiAgentsResponse`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct GetAiAgentsResponse {
    /// Port of `AiAgents`.
    #[serde(default, deserialize_with = "null_as_default")]
    pub ai_agents: Vec<AiAgentConfiguration>,
}

/// Adds an AI agent, or replaces the one with the same identifier (C#'s
/// `AddOrUpdateAiAgentOperation`). The agent needs a sample object or an output schema;
/// [`with_sample`](Self::with_sample) makes the sample object from a value.
///
/// ```no_run
/// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// use ravendb_client::documents::operations::ai::agents::{
///     AddOrUpdateAiAgentOperation, AiAgentConfiguration,
/// };
///
/// #[derive(serde::Serialize)]
/// struct Answer {
///     text: String,
/// }
///
/// let agent = AiAgentConfiguration::new("support", "chat-model", "You answer questions.");
/// let operation = AddOrUpdateAiAgentOperation::new(agent)
///     .with_sample(&Answer { text: "the answer".to_owned() })?;
/// let result = store.maintenance().send(operation).await?;
/// println!("agent {:?}", result.identifier);
/// # Ok(()) }
/// ```
#[derive(Debug, Clone)]
pub struct AddOrUpdateAiAgentOperation {
    configuration: AiAgentConfiguration,
}

impl AddOrUpdateAiAgentOperation {
    /// Port of `AddOrUpdateAiAgentOperation(configuration)`.
    pub fn new(configuration: AiAgentConfiguration) -> Self {
        Self { configuration }
    }

    /// Port of `AddOrUpdateAiAgentOperation(configuration, sampleObject)`: when the agent has
    /// neither a sample object nor an output schema, `sample` (as JSON) becomes its sample
    /// object.
    pub fn with_sample<T: Serialize>(mut self, sample: &T) -> Result<Self> {
        if has_no_sample_object_or_schema(&self.configuration) {
            self.configuration.sample_object = Some(
                serde_json::to_string(sample)
                    .map_err(|e| Error::serialization("the sample object", e))?,
            );
        }
        Ok(self)
    }
}

fn has_no_sample_object_or_schema(configuration: &AiAgentConfiguration) -> bool {
    let blank = |value: &Option<String>| value.as_deref().is_none_or(|v| v.trim().is_empty());
    blank(&configuration.output_schema) && blank(&configuration.sample_object)
}

impl MaintenanceOperation for AddOrUpdateAiAgentOperation {
    type Command = AddOrUpdateAiAgentCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        if has_no_sample_object_or_schema(&self.configuration) {
            // C#'s message, which interpolates the (empty) schema instead of its name.
            return Err(Error::invalid_argument(
                "Please provide a non-empty value for either  or SampleObject is required.",
            ));
        }
        Ok(AddOrUpdateAiAgentCommand {
            configuration: RequestBody::json(&self.configuration)?,
            raft_unique_request_id: RaftIdGenerator::new_id(),
            result: None,
        })
    }
}

/// `PUT /databases/{database}/admin/ai/agent` (C#'s private
/// `AddOrUpdateAiAgentOperationCommand`, a Raft command).
#[derive(Debug, Clone)]
pub struct AddOrUpdateAiAgentCommand {
    configuration: RequestBody,
    raft_unique_request_id: String,
    result: Option<AiAgentConfigurationResult>,
}

impl RavenCommand for AddOrUpdateAiAgentCommand {
    type Result = AiAgentConfigurationResult;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::put(format!(
            "{}/databases/{}/admin/ai/agent",
            node.url, node.database
        ))
        .with_body(self.configuration.clone()))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = Some(read_result(response)?);
        Ok(())
    }

    fn into_result(self) -> AiAgentConfigurationResult {
        take_result(self.result, "AddOrUpdateAiAgentCommand")
    }

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}

fn read_result(response: Option<&[u8]>) -> Result<AiAgentConfigurationResult> {
    let Some(response) = response else {
        return Err(Error::invalid_response());
    };
    serde_json::from_slice(response).map_err(|e| Error::deserialization("the AI agent result", e))
}

/// Reads the AI agents of the database, or one of them (C#'s `GetAiAgentsOperation`).
#[derive(Debug, Clone, Default)]
pub struct GetAiAgentsOperation {
    agent_id: Option<String>,
}

impl GetAiAgentsOperation {
    /// Port of `GetAiAgentsOperation()`: every agent.
    pub fn new() -> Self {
        Self::default()
    }

    /// Port of `GetAiAgentsOperation(agentId)`: the agent with this identifier. Fails, as C#
    /// throws, when it is empty.
    pub fn by_identifier(agent_id: impl Into<String>) -> Result<Self> {
        let agent_id = agent_id.into();
        if agent_id.is_empty() {
            return Err(Error::invalid_argument("agentId cannot be null or empty"));
        }
        Ok(Self {
            agent_id: Some(agent_id),
        })
    }
}

impl MaintenanceOperation for GetAiAgentsOperation {
    type Command = GetAiAgentsCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        Ok(GetAiAgentsCommand {
            agent_id: self.agent_id.clone(),
            result: None,
        })
    }
}

/// `GET /databases/{database}/admin/ai/agent[?agentId=…]` (C#'s private
/// `GetAiAgentOperationCommand`).
#[derive(Debug, Clone)]
pub struct GetAiAgentsCommand {
    agent_id: Option<String>,
    result: Option<GetAiAgentsResponse>,
}

impl RavenCommand for GetAiAgentsCommand {
    type Result = GetAiAgentsResponse;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        let mut url = format!("{}/databases/{}/admin/ai/agent", node.url, node.database);
        if let Some(agent_id) = self.agent_id.as_deref().filter(|id| !id.is_empty()) {
            url.push_str("?agentId=");
            url.push_str(&escape_data_string(agent_id));
        }
        Ok(RavenRequest::get(url))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        let Some(response) = response else {
            return Err(Error::invalid_response());
        };
        self.result = Some(
            serde_json::from_slice(response)
                .map_err(|e| Error::deserialization("the AI agents", e))?,
        );
        Ok(())
    }

    fn into_result(self) -> GetAiAgentsResponse {
        take_result(self.result, "GetAiAgentsCommand")
    }
}

/// Deletes an AI agent (C#'s `DeleteAiAgentOperation`).
#[derive(Debug, Clone)]
pub struct DeleteAiAgentOperation {
    identifier: String,
}

impl DeleteAiAgentOperation {
    /// Port of `DeleteAiAgentOperation(identifier)`. Fails, as C# throws, when it is empty.
    pub fn new(identifier: impl Into<String>) -> Result<Self> {
        let identifier = identifier.into();
        if identifier.is_empty() {
            return Err(Error::invalid_argument(
                "identifier cannot be null or empty",
            ));
        }
        Ok(Self { identifier })
    }
}

impl MaintenanceOperation for DeleteAiAgentOperation {
    type Command = DeleteAiAgentCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        Ok(DeleteAiAgentCommand {
            identifier: self.identifier.clone(),
            raft_unique_request_id: RaftIdGenerator::new_id(),
            result: None,
        })
    }
}

/// `DELETE /databases/{database}/admin/ai/agent?agentId=…` (C#'s private
/// `DeleteAiAgentOperationCommand`, a Raft command).
#[derive(Debug, Clone)]
pub struct DeleteAiAgentCommand {
    identifier: String,
    raft_unique_request_id: String,
    result: Option<AiAgentConfigurationResult>,
}

impl RavenCommand for DeleteAiAgentCommand {
    type Result = AiAgentConfigurationResult;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::delete(format!(
            "{}/databases/{}/admin/ai/agent?agentId={}",
            node.url,
            node.database,
            escape_data_string(&self.identifier)
        )))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = Some(read_result(response)?);
        Ok(())
    }

    fn into_result(self) -> AiAgentConfigurationResult {
        take_result(self.result, "DeleteAiAgentCommand")
    }

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}
