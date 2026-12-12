//! Port of `Raven.Client/ServerWide/Operations/OngoingTasks/DeleteServerWideTaskOperation.cs`,
//! `ToggleServerWideTaskStateOperation.cs`, `ServerWideTaskResponse.cs`, `IServerWideTask.cs`
//! and `ServerWideExtensions.cs`, plus `OngoingTaskType` (from
//! `Documents/Operations/OngoingTasks/GetTaskInfoResult.cs`).

use crate::documents::conventions::DocumentConventions;
use crate::exceptions::Result;
use crate::http::{RavenCommand, RavenRequest, ResponseType, ServerNode};
use crate::server_wide::operations::ServerOperation;
use crate::server_wide::support::dotnet_bool;
use crate::util::macros::server_enum;
use crate::util::{RaftIdGenerator, escape_data_string};
use serde::{Deserialize, Serialize};

server_enum! {
    /// Port of `OngoingTaskType`: the kind of an ongoing task.
    pub enum OngoingTaskType {
        /// `Replication`: external replication.
        Replication,
        /// `RavenEtl`.
        RavenEtl,
        /// `SqlEtl`.
        SqlEtl,
        /// `OlapEtl`.
        OlapEtl,
        /// `ElasticSearchEtl`.
        ElasticSearchEtl,
        /// `QueueEtl`.
        QueueEtl,
        /// `Backup`: periodic backup.
        Backup,
        /// `Subscription`.
        Subscription,
        /// `PullReplicationAsHub`.
        PullReplicationAsHub,
        /// `PullReplicationAsSink`.
        PullReplicationAsSink,
        /// `QueueSink`.
        QueueSink,
    }
}

/// Port of `ServerWideTaskResponse` (and `PutServerWideBackupConfigurationResponse`,
/// `ServerWideExternalReplicationResponse`): the name the server gave the task.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct ServerWideTaskResponse {
    /// Port of `Name`.
    #[serde(default)]
    pub name: Option<String>,
    /// Port of `RaftCommandIndex`.
    #[serde(default)]
    pub raft_command_index: i64,
}

/// Port of `ServerWideExtensions.IsExcluded`: whether `database_name` is among the excluded
/// databases (case-insensitive).
pub(crate) fn is_excluded(excluded_databases: Option<&[String]>, database_name: &str) -> bool {
    excluded_databases
        .unwrap_or_default()
        .iter()
        .any(|d| d.to_lowercase() == database_name.to_lowercase())
}

/// Port of `IServerWideTask`: a task defined once for every database of the server, except
/// the excluded ones.
pub trait ServerWideTask {
    /// Port of `ExcludedDatabases`: the databases that don't get the task.
    fn excluded_databases(&self) -> Option<&[String]>;

    /// Port of the internal `ServerWideExtensions.IsExcluded`: whether the database doesn't
    /// get the task (case-insensitive).
    fn is_excluded(&self, database_name: &str) -> bool {
        is_excluded(self.excluded_databases(), database_name)
    }
}

/// The URL of `GET /admin/configuration/server-wide/tasks?type=…&name=…`.
pub(crate) fn tasks_url(
    node: &ServerNode,
    task_type: &OngoingTaskType,
    name: Option<&str>,
) -> String {
    let mut url = format!(
        "{}/admin/configuration/server-wide/tasks?type={task_type}",
        node.url
    );
    if let Some(name) = name {
        url.push_str("&name=");
        url.push_str(&escape_data_string(name));
    }
    url
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct TasksResponse<T> {
    #[serde(default = "Vec::new")]
    results: Vec<T>,
}

/// Reads `{"Results":[…]}` (C#'s `GetServerWide…sResponse`); `None` for a missing response.
pub(crate) fn parse_tasks<T: serde::de::DeserializeOwned>(
    response: Option<&[u8]>,
    what: &str,
) -> Result<Option<Vec<T>>> {
    Ok(
        crate::server_wide::support::parse_optional::<TasksResponse<T>>(response, what)?
            .map(|r| r.results),
    )
}

/// Reads the single task of a by-name request: none for a missing response or no results,
/// and an invalid response for more than one.
pub(crate) fn parse_single_task<T: serde::de::DeserializeOwned>(
    response: Option<&[u8]>,
    what: &str,
) -> Result<Option<T>> {
    let Some(mut results) = parse_tasks(response, what)? else {
        return Ok(None);
    };
    if results.len() > 1 {
        return Err(crate::exceptions::Error::invalid_response());
    }
    Ok(results.pop())
}

/// Deletes a server-wide task (C#'s `DeleteServerWideTaskOperation`).
#[derive(Debug, Clone)]
pub struct DeleteServerWideTaskOperation {
    name: String,
    task_type: OngoingTaskType,
}

impl DeleteServerWideTaskOperation {
    /// Port of `DeleteServerWideTaskOperation(name, type)`.
    pub fn new(name: impl Into<String>, task_type: OngoingTaskType) -> Self {
        Self {
            name: name.into(),
            task_type,
        }
    }
}

impl ServerOperation for DeleteServerWideTaskOperation {
    type Command = DeleteServerWideTaskCommand;

    fn get_command(
        &self,
        _conventions: &DocumentConventions,
    ) -> Result<DeleteServerWideTaskCommand> {
        Ok(DeleteServerWideTaskCommand {
            name: self.name.clone(),
            task_type: self.task_type.clone(),
            raft_unique_request_id: RaftIdGenerator::new_id(),
        })
    }
}

/// `DELETE /admin/configuration/server-wide/task?type=…&name=…` (C#'s private
/// `DeleteServerWideTaskCommand`).
#[derive(Debug, Clone)]
pub struct DeleteServerWideTaskCommand {
    name: String,
    task_type: OngoingTaskType,
    raft_unique_request_id: String,
}

impl RavenCommand for DeleteServerWideTaskCommand {
    type Result = ();

    fn is_read_request(&self) -> bool {
        false
    }

    fn response_type(&self) -> ResponseType {
        ResponseType::Empty
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::delete(format!(
            "{}/admin/configuration/server-wide/task?type={}&name={}",
            node.url,
            self.task_type,
            escape_data_string(&self.name)
        )))
    }

    fn into_result(self) {}

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}

/// Disables or enables a server-wide task (C#'s `ToggleServerWideTaskStateOperation`).
#[derive(Debug, Clone)]
pub struct ToggleServerWideTaskStateOperation {
    name: String,
    task_type: OngoingTaskType,
    disable: bool,
}

impl ToggleServerWideTaskStateOperation {
    /// Port of `ToggleServerWideTaskStateOperation(name, type, disable)`.
    pub fn new(name: impl Into<String>, task_type: OngoingTaskType, disable: bool) -> Self {
        Self {
            name: name.into(),
            task_type,
            disable,
        }
    }
}

impl ServerOperation for ToggleServerWideTaskStateOperation {
    type Command = ToggleServerWideTaskStateCommand;

    fn get_command(
        &self,
        _conventions: &DocumentConventions,
    ) -> Result<ToggleServerWideTaskStateCommand> {
        Ok(ToggleServerWideTaskStateCommand {
            name: self.name.clone(),
            task_type: self.task_type.clone(),
            disable: self.disable,
            raft_unique_request_id: RaftIdGenerator::new_id(),
        })
    }
}

/// `POST /admin/configuration/server-wide/state?type=…&name=…&disable=…` (C#'s private
/// `ToggleServerWideTaskStateCommand`).
#[derive(Debug, Clone)]
pub struct ToggleServerWideTaskStateCommand {
    name: String,
    task_type: OngoingTaskType,
    disable: bool,
    raft_unique_request_id: String,
}

impl RavenCommand for ToggleServerWideTaskStateCommand {
    type Result = ();

    fn is_read_request(&self) -> bool {
        false
    }

    fn response_type(&self) -> ResponseType {
        ResponseType::Empty
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::post(format!(
            "{}/admin/configuration/server-wide/state?type={}&name={}&disable={}",
            node.url,
            self.task_type,
            escape_data_string(&self.name),
            dotnet_bool(self.disable)
        )))
    }

    fn into_result(self) {}

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn excludes_case_insensitively() {
        let excluded = vec!["Db1".to_owned()];
        assert!(is_excluded(Some(&excluded), "dB1"));
        assert!(!is_excluded(Some(&excluded), "db2"));
        assert!(!is_excluded(None, "db1"));
        assert_eq!(
            OngoingTaskType::from("QueueSink"),
            OngoingTaskType::QueueSink
        );
        assert_eq!(OngoingTaskType::default(), OngoingTaskType::Replication);
    }

    #[test]
    fn reads_task_lists() {
        assert_eq!(parse_tasks::<i32>(None, "x").unwrap(), None);
        assert_eq!(
            parse_tasks::<i32>(Some(br#"{"Results":[1,2]}"#), "x").unwrap(),
            Some(vec![1, 2])
        );
        assert_eq!(
            parse_single_task::<i32>(Some(br#"{"Results":[]}"#), "x").unwrap(),
            None
        );
        assert_eq!(
            parse_single_task::<i32>(Some(br#"{"Results":[3]}"#), "x").unwrap(),
            Some(3)
        );
        assert!(parse_single_task::<i32>(Some(br#"{"Results":[1,2]}"#), "x").is_err());
    }
}
