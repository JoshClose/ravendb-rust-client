//! Port of `Raven.Client/Documents/Operations/OngoingTasks/GetOngoingTaskInfoOperation.cs`.

use super::{OngoingTask, OngoingTaskType};
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::MaintenanceOperation;
use crate::exceptions::{Error, Result};
use crate::http::{RavenCommand, RavenRequest, ServerNode};
use crate::util::escape_data_string;

/// Reads the details of an ongoing task, by id or by name (C#'s
/// `GetOngoingTaskInfoOperation`). The task type picks the [`OngoingTask`] variant.
///
/// ```no_run
/// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// use ravendb_client::documents::operations::ongoing_tasks::{
///     GetOngoingTaskInfoOperation, OngoingTask, OngoingTaskType,
/// };
///
/// let operation = GetOngoingTaskInfoOperation::by_name("nightly", OngoingTaskType::Backup);
/// if let Some(OngoingTask::Backup(backup)) = store.maintenance().send(operation).await? {
///     println!("next backup: {:?}", backup.next_backup);
/// }
/// # Ok(()) }
/// ```
#[derive(Debug, Clone)]
pub struct GetOngoingTaskInfoOperation {
    task_name: Option<String>,
    task_id: i64,
    task_type: OngoingTaskType,
}

impl GetOngoingTaskInfoOperation {
    /// Port of `GetOngoingTaskInfoOperation(taskId, type)`. Hubs (`PullReplicationAsHub`)
    /// are read with
    /// [`GetPullReplicationTasksInfoOperation`](super::GetPullReplicationTasksInfoOperation)
    /// instead, so that type is an error, as in C#.
    pub fn new(task_id: i64, task_type: OngoingTaskType) -> Result<Self> {
        if task_type == OngoingTaskType::PullReplicationAsHub {
            return Err(Error::invalid_argument(
                "PullReplicationAsHub type is not supported. Please use GetPullReplicationTasksInfoOperation instead.",
            ));
        }
        Ok(Self {
            task_name: None,
            task_id,
            task_type,
        })
    }

    /// Port of `GetOngoingTaskInfoOperation(taskName, type)`. A blank name fails when the
    /// command is built, as in C#.
    pub fn by_name(task_name: impl Into<String>, task_type: OngoingTaskType) -> Self {
        Self {
            task_name: Some(task_name.into()),
            task_id: 0,
            task_type,
        }
    }
}

impl MaintenanceOperation for GetOngoingTaskInfoOperation {
    type Command = GetOngoingTaskInfoCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        match &self.task_name {
            Some(task_name) => {
                GetOngoingTaskInfoCommand::by_name(task_name.clone(), self.task_type.clone())
            }
            None => Ok(GetOngoingTaskInfoCommand::new(
                self.task_id,
                self.task_type.clone(),
            )),
        }
    }
}

/// `GET /databases/{database}/task?key=…&type=…` or `?taskName=…&type=…` (C#'s internal
/// `GetOngoingTaskInfoOperation.GetOngoingTaskInfoCommand`).
#[derive(Debug, Clone)]
pub struct GetOngoingTaskInfoCommand {
    task_name: Option<String>,
    task_id: i64,
    task_type: OngoingTaskType,
    result: Option<OngoingTask>,
}

impl GetOngoingTaskInfoCommand {
    /// Port of `GetOngoingTaskInfoCommand(taskId, type)`.
    pub fn new(task_id: i64, task_type: OngoingTaskType) -> Self {
        Self {
            task_name: None,
            task_id,
            task_type,
            result: None,
        }
    }

    /// Port of `GetOngoingTaskInfoCommand(taskName, type)`: fails when the name is empty or
    /// whitespace.
    pub fn by_name(task_name: impl Into<String>, task_type: OngoingTaskType) -> Result<Self> {
        let task_name = task_name.into();
        if task_name.trim().is_empty() {
            return Err(Error::invalid_argument(
                "Value cannot be null or whitespace. (Parameter 'taskName')",
            ));
        }
        Ok(Self {
            task_name: Some(task_name),
            task_id: 0,
            task_type,
            result: None,
        })
    }
}

impl RavenCommand for GetOngoingTaskInfoCommand {
    /// `None` when the server sent no body (the task doesn't exist).
    type Result = Option<OngoingTask>;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        let url = match &self.task_name {
            Some(task_name) => format!(
                "{}/databases/{}/task?taskName={}&type={}",
                node.url,
                node.database,
                escape_data_string(task_name),
                self.task_type
            ),
            None => format!(
                "{}/databases/{}/task?key={}&type={}",
                node.url, node.database, self.task_id, self.task_type
            ),
        };
        Ok(RavenRequest::get(url))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        if let Some(response) = response {
            self.result = Some(OngoingTask::from_json_as(&self.task_type, response)?);
        }
        Ok(())
    }

    fn into_result(self) -> Self::Result {
        self.result
    }
}
