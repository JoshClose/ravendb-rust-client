//! Port of `Raven.Client/Documents/Operations/Replication/ExternalReplication.cs`,
//! `ExternalReplicationBase.cs` and `IExternalReplication.cs`.
//!
//! C#'s base classes (`ReplicationNode`, `ExternalReplicationBase`) become fields repeated in
//! each destination struct, written in the order C#'s `ToJson` writes them, and the
//! [`ReplicationNode`] trait. Not ported: `GetTaskKey`, `IsEqualTo`, `Equals`, `GetHashCode`
//! and `RemoveExternalReplication`, which the server uses, and `ToAuditJson`; the internal
//! `IExternalReplication` interface has no Rust counterpart (the fields are public).

use crate::documents::replication::{
    ReplicationNode, ReplicationType, ReplicationTypeTag, tag, url_trimmed,
};
use crate::exceptions::{Error, Result};
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// Port of `ExternalReplication`: replicates this database to a database in another cluster
/// (or another database of this one), through a RavenDB connection string.
///
/// ```
/// use ravendb_client::documents::operations::replication::ExternalReplication;
///
/// let mut replication = ExternalReplication::new("Northwind-copy", "copy-connection")?;
/// replication.name = Some("to the copy".to_owned());
/// # Ok::<(), ravendb_client::Error>(())
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct ExternalReplication {
    /// Port of `ReplicationNode.Database`: the destination database.
    #[serde(default)]
    pub database: Option<String>,
    /// Port of `ReplicationNode.Url`. Written without trailing slashes, as C#'s setter
    /// stores it.
    #[serde(default, with = "crate::documents::replication::url_serde")]
    pub url: Option<String>,
    /// Port of `ReplicationNode.Disabled`.
    #[serde(default)]
    pub disabled: bool,
    #[serde(default, rename = "Type")]
    replication_type: ReplicationTypeTag<{ tag::EXTERNAL }>,
    /// Port of `ExternalReplicationBase.TaskId`: 0 for a new task.
    #[serde(default)]
    pub task_id: i64,
    /// Port of `ExternalReplicationBase.Name`: the task name (the server picks one if `None`).
    #[serde(default)]
    pub name: Option<String>,
    /// Port of `ExternalReplicationBase.MentorNode`.
    #[serde(default)]
    pub mentor_node: Option<String>,
    /// Port of `ExternalReplicationBase.PinToMentorNode`.
    #[serde(default)]
    pub pin_to_mentor_node: bool,
    /// Port of `ExternalReplicationBase.ConnectionStringName`: the RavenDB connection string
    /// to the destination.
    #[serde(default)]
    pub connection_string_name: Option<String>,
    /// Port of `DelayReplicationFor`: how long changes wait before they are replicated.
    #[serde(default, with = "crate::serde::time_span")]
    pub delay_replication_for: Duration,
}

impl ExternalReplication {
    /// Port of `ExternalReplication(database, connectionStringName)`. Fails when either is
    /// empty.
    pub fn new(
        database: impl Into<String>,
        connection_string_name: impl Into<String>,
    ) -> Result<Self> {
        let (database, connection_string_name) =
            check_destination(database.into(), connection_string_name.into())?;
        Ok(Self {
            database: Some(database),
            connection_string_name: Some(connection_string_name),
            ..Self::default()
        })
    }

    /// Port of `AssertValidReplication`: the connection string name must be set.
    pub fn assert_valid_replication(&self) -> Result<()> {
        assert_connection_string_name(&self.connection_string_name)
    }

    /// Port of `GetDefaultTaskName`: the name the server gives a task without one.
    pub fn default_task_name(&self) -> String {
        format!(
            "External Replication to {}",
            self.connection_string_name.as_deref().unwrap_or_default()
        )
    }
}

impl ReplicationNode for ExternalReplication {
    fn database(&self) -> Option<&str> {
        self.database.as_deref()
    }

    fn url(&self) -> Option<&str> {
        url_trimmed(&self.url)
    }

    fn disabled(&self) -> bool {
        self.disabled
    }

    fn replication_type(&self) -> ReplicationType {
        self.replication_type.replication_type()
    }
}

/// Port of the `ExternalReplicationBase(database, connectionStringName)` checks.
pub(crate) fn check_destination(
    database: String,
    connection_string_name: String,
) -> Result<(String, String)> {
    if connection_string_name.is_empty() {
        return Err(Error::invalid_argument(
            "Value cannot be null. (Parameter 'connectionStringName')",
        ));
    }
    if database.is_empty() {
        return Err(Error::invalid_argument(
            "Value cannot be null. (Parameter 'database')",
        ));
    }
    Ok((database, connection_string_name))
}

/// Port of `ExternalReplicationBase.AssertValidReplication`.
pub(crate) fn assert_connection_string_name(name: &Option<String>) -> Result<()> {
    if name.as_deref().unwrap_or_default().is_empty() {
        return Err(Error::invalid_argument(
            "Value cannot be null. (Parameter 'ConnectionStringName')",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_its_arguments() {
        assert!(ExternalReplication::new("db", "").is_err());
        assert!(ExternalReplication::new("", "cs").is_err());
        let replication = ExternalReplication::new("db", "cs").unwrap();
        assert!(replication.assert_valid_replication().is_ok());
        assert!(
            ExternalReplication::default()
                .assert_valid_replication()
                .is_err()
        );
        assert_eq!(
            replication.default_task_name(),
            "External Replication to cs"
        );
        assert_eq!(replication.replication_type(), ReplicationType::External);
        assert_eq!(replication.describe(), "[db @ ]");
    }

    #[test]
    fn reads_what_the_server_writes() {
        let json = r#"{"Database":"b","Url":"http://b:8080/","Disabled":true,"Type":"External","TaskId":3,"Name":"x","MentorNode":null,"PinToMentorNode":false,"ConnectionStringName":"cs","DelayReplicationFor":"1.00:00:00","Later":1}"#;
        let replication: ExternalReplication = serde_json::from_str(json).unwrap();
        assert_eq!(replication.url(), Some("http://b:8080"));
        assert!(replication.disabled);
        assert_eq!(replication.task_id, 3);
        assert_eq!(
            replication.delay_replication_for,
            Duration::from_secs(86_400)
        );
    }
}
