//! Ports of the AI task operations in `Raven.Client/Documents/Operations/AI`:
//! `AddEmbeddingsGenerationOperation`, `UpdateEmbeddingsGenerationOperation`,
//! `AddGenAiOperation`, `UpdateGenAiOperation` and `AddAiTaskOperationResult` (with
//! `AddEmbeddingsGenerationOperationResult` and `AddGenAiOperationResult`).

use super::gen_ai::TRANSFORMATION_NAME as GEN_AI_TRANSFORMATION_NAME;
use super::{EmbeddingsGenerationConfiguration, GenAiConfiguration};
use crate::documents::StartingPointChangeVector;
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::MaintenanceOperation;
use crate::documents::operations::etl::UpdateEtlCommand;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, RequestBody, ServerNode};
use crate::util::{RaftIdGenerator, escape_data_string};
use serde::{Deserialize, Serialize};

/// Port of `AddAiTaskOperationResult` (the result of `AddEmbeddingsGenerationOperation` and
/// `AddGenAiOperation`): `AddEtlOperationResult` with the task's identifier.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct AddAiTaskOperationResult {
    /// Port of `Identifier`: the identifier the task has (generated from the name when none
    /// was given).
    pub identifier: Option<String>,
    /// Port of `RaftCommandIndex`.
    pub raft_command_index: i64,
    /// Port of `TaskId`.
    pub task_id: i64,
}

/// Port of `AddEmbeddingsGenerationOperationResult`.
pub type AddEmbeddingsGenerationOperationResult = AddAiTaskOperationResult;

/// Port of `AddGenAiOperationResult`.
pub type AddGenAiOperationResult = AddAiTaskOperationResult;

/// Adds an embeddings generation task (C#'s `AddEmbeddingsGenerationOperation`). Its AI
/// connection string must exist already.
///
/// ```no_run
/// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// use ravendb_client::documents::operations::ai::{
///     AddEmbeddingsGenerationOperation, ChunkingMethod, ChunkingOptions,
///     EmbeddingPathConfiguration, EmbeddingsGenerationConfiguration,
/// };
///
/// let task = EmbeddingsGenerationConfiguration::new("products", "embeddings-model", "Products")
///     .with_path(EmbeddingPathConfiguration::new(
///         "Description",
///         ChunkingOptions::new(ChunkingMethod::PlainTextSplit, 256),
///     ));
/// let result = store
///     .maintenance()
///     .send(AddEmbeddingsGenerationOperation::new(task))
///     .await?;
/// println!("task {} ({:?})", result.task_id, result.identifier);
/// # Ok(()) }
/// ```
#[derive(Debug, Clone)]
pub struct AddEmbeddingsGenerationOperation {
    configuration: EmbeddingsGenerationConfiguration,
}

impl AddEmbeddingsGenerationOperation {
    /// Port of `AddEmbeddingsGenerationOperation(configuration)`.
    pub fn new(configuration: EmbeddingsGenerationConfiguration) -> Self {
        Self { configuration }
    }
}

impl MaintenanceOperation for AddEmbeddingsGenerationOperation {
    type Command = AddAiTaskCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        Ok(AddAiTaskCommand::new(
            RequestBody::json(&self.configuration)?,
            None,
        ))
    }
}

/// Replaces the configuration of an embeddings generation task (C#'s
/// `UpdateEmbeddingsGenerationOperation`). The server gives the task a new id.
#[derive(Debug, Clone)]
pub struct UpdateEmbeddingsGenerationOperation {
    task_id: i64,
    configuration: EmbeddingsGenerationConfiguration,
    reset: bool,
}

impl UpdateEmbeddingsGenerationOperation {
    /// Port of `UpdateEmbeddingsGenerationOperation(taskId, configuration)`.
    pub fn new(task_id: i64, configuration: EmbeddingsGenerationConfiguration) -> Self {
        Self {
            task_id,
            configuration,
            reset: false,
        }
    }

    /// Port of the `reset` argument: generate the embeddings of every document again.
    pub fn reset(mut self, reset: bool) -> Self {
        self.reset = reset;
        self
    }
}

impl MaintenanceOperation for UpdateEmbeddingsGenerationOperation {
    type Command = UpdateEtlCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        let reset = self
            .reset
            .then(|| vec![self.configuration.transformation_name().to_owned()]);
        Ok(UpdateEtlCommand::new(
            self.task_id,
            RequestBody::json(&self.configuration)?,
            reset,
        ))
    }
}

/// Adds a GenAI task (C#'s `AddGenAiOperation`), starting at `starting_point` (only documents
/// changed from now on by default). Its AI connection string must exist already.
#[derive(Debug, Clone)]
pub struct AddGenAiOperation {
    configuration: GenAiConfiguration,
    starting_point: StartingPointChangeVector,
}

impl AddGenAiOperation {
    /// Port of `AddGenAiOperation(configuration)`.
    pub fn new(configuration: GenAiConfiguration) -> Self {
        Self {
            configuration,
            starting_point: StartingPointChangeVector::last_document(),
        }
    }

    /// Port of the `startingPoint` argument.
    pub fn starting_point(mut self, starting_point: StartingPointChangeVector) -> Self {
        self.starting_point = starting_point;
        self
    }
}

impl MaintenanceOperation for AddGenAiOperation {
    type Command = AddAiTaskCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        Ok(AddAiTaskCommand::new(
            RequestBody::json(&self.configuration)?,
            Some(self.starting_point.value().to_owned()),
        ))
    }
}

/// Replaces the configuration of a GenAI task (C#'s `UpdateGenAiOperation`), keeping where it
/// is unless a starting point is given. The server gives the task a new id.
#[derive(Debug, Clone)]
pub struct UpdateGenAiOperation {
    task_id: i64,
    configuration: GenAiConfiguration,
    starting_point: StartingPointChangeVector,
    reset: bool,
}

impl UpdateGenAiOperation {
    /// Port of `UpdateGenAiOperation(taskId, configuration)`.
    pub fn new(task_id: i64, configuration: GenAiConfiguration) -> Self {
        Self {
            task_id,
            configuration,
            starting_point: StartingPointChangeVector::do_not_change(),
            reset: false,
        }
    }

    /// Port of the `startingPoint` argument.
    pub fn starting_point(mut self, starting_point: StartingPointChangeVector) -> Self {
        self.starting_point = starting_point;
        self
    }

    /// Port of the `reset` argument: process every document again.
    pub fn reset(mut self, reset: bool) -> Self {
        self.reset = reset;
        self
    }
}

impl MaintenanceOperation for UpdateGenAiOperation {
    type Command = UpdateEtlCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        let reset = self
            .reset
            .then(|| vec![GEN_AI_TRANSFORMATION_NAME.to_owned()]);
        let mut command =
            UpdateEtlCommand::new(self.task_id, RequestBody::json(&self.configuration)?, reset);
        command.query_suffix = format!(
            "&changeVector={}",
            escape_data_string(self.starting_point.value())
        );
        Ok(command)
    }
}

/// `PUT /databases/{database}/admin/etl[?changeVector=…]` (C#'s internal
/// `AddEmbeddingsGenerationCommand` and `AddGenAiCommand`, Raft commands).
#[derive(Debug, Clone)]
pub struct AddAiTaskCommand {
    configuration: RequestBody,
    change_vector: Option<String>,
    raft_unique_request_id: String,
    result: Option<AddAiTaskOperationResult>,
}

impl AddAiTaskCommand {
    fn new(configuration: RequestBody, change_vector: Option<String>) -> Self {
        Self {
            configuration,
            change_vector,
            raft_unique_request_id: RaftIdGenerator::new_id(),
            result: None,
        }
    }
}

impl RavenCommand for AddAiTaskCommand {
    type Result = AddAiTaskOperationResult;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        let mut url = format!("{}/databases/{}/admin/etl", node.url, node.database);
        if let Some(change_vector) = &self.change_vector {
            url.push_str("?changeVector=");
            url.push_str(&escape_data_string(change_vector));
        }
        Ok(RavenRequest::put(url).with_body(self.configuration.clone()))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        let Some(response) = response else {
            return Err(Error::invalid_response());
        };
        self.result = Some(
            serde_json::from_slice(response)
                .map_err(|e| Error::deserialization("the AI task result", e))?,
        );
        Ok(())
    }

    fn into_result(self) -> AddAiTaskOperationResult {
        take_result(self.result, "AddAiTaskCommand")
    }

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}
