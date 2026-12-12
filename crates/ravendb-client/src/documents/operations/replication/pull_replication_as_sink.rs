//! Port of `Raven.Client/Documents/Operations/Replication/PullReplicationAsSink.cs`.
//!
//! Not ported: `GetTaskKey`, `IsEqualTo` (server-side) and `ToAuditJson`.

use super::PullReplicationMode;
use super::external_replication::{assert_connection_string_name, check_destination};
use crate::documents::replication::{
    ReplicationNode, ReplicationType, ReplicationTypeTag, tag, url_trimmed,
};
use crate::exceptions::Result;
use crate::util::macros::debug_with_secrets;
use serde::ser::SerializeStruct;
use serde::{Deserialize, Serialize, Serializer};

/// Port of `PullReplicationAsSink`: a sink task that pulls from (and optionally pushes to) a
/// replication hub defined on another database.
///
/// The certificate (with its private key) and its password never appear in `Debug` output.
#[derive(Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct PullReplicationAsSink {
    /// Port of `ReplicationNode.Database`: the hub's database.
    #[serde(default)]
    pub database: Option<String>,
    /// Port of `ReplicationNode.Url`, written without trailing slashes.
    #[serde(default, with = "crate::documents::replication::url_serde")]
    pub url: Option<String>,
    /// Port of `ReplicationNode.Disabled`.
    #[serde(default)]
    pub disabled: bool,
    #[serde(default, rename = "Type")]
    replication_type: ReplicationTypeTag<{ tag::PULL_AS_SINK }>,
    /// Port of `ExternalReplicationBase.TaskId`: 0 for a new task.
    #[serde(default)]
    pub task_id: i64,
    /// Port of `ExternalReplicationBase.Name`: the task name.
    #[serde(default)]
    pub name: Option<String>,
    /// Port of `ExternalReplicationBase.MentorNode`.
    #[serde(default)]
    pub mentor_node: Option<String>,
    /// Port of `ExternalReplicationBase.PinToMentorNode`.
    #[serde(default)]
    pub pin_to_mentor_node: bool,
    /// Port of `ExternalReplicationBase.ConnectionStringName`: the RavenDB connection string
    /// to the hub.
    #[serde(default)]
    pub connection_string_name: Option<String>,
    /// Port of `Mode` (`HubToSink` by default).
    #[serde(default = "hub_to_sink")]
    pub mode: PullReplicationMode,
    /// Port of `HubName`: the hub task to replicate with. Required.
    #[serde(default)]
    pub hub_name: Option<String>,
    /// Port of `CertificateWithPrivateKey`: the sink's certificate with its private key, in
    /// base64.
    #[serde(default)]
    pub certificate_with_private_key: Option<String>,
    /// Port of `CertificatePassword`.
    #[serde(default)]
    pub certificate_password: Option<String>,
    /// Port of `AllowedHubToSinkPaths`.
    #[serde(default)]
    pub allowed_hub_to_sink_paths: Option<Vec<String>>,
    /// Port of `AllowedSinkToHubPaths`.
    #[serde(default)]
    pub allowed_sink_to_hub_paths: Option<Vec<String>>,
    /// Port of `AccessName`: the hub access the sink connects with.
    #[serde(default)]
    pub access_name: Option<String>,
}

fn hub_to_sink() -> PullReplicationMode {
    PullReplicationMode::HUB_TO_SINK
}

debug_with_secrets!(PullReplicationAsSink {
    database,
    url,
    disabled,
    replication_type,
    task_id,
    name,
    mentor_node,
    pin_to_mentor_node,
    connection_string_name,
    mode,
    hub_name,
    allowed_hub_to_sink_paths,
    allowed_sink_to_hub_paths,
    access_name,
} secrets {
    certificate_with_private_key,
    certificate_password,
});

impl Default for PullReplicationAsSink {
    fn default() -> Self {
        Self {
            database: None,
            url: None,
            disabled: false,
            replication_type: ReplicationTypeTag,
            task_id: 0,
            name: None,
            mentor_node: None,
            pin_to_mentor_node: false,
            connection_string_name: None,
            mode: hub_to_sink(),
            hub_name: None,
            certificate_with_private_key: None,
            certificate_password: None,
            allowed_hub_to_sink_paths: None,
            allowed_sink_to_hub_paths: None,
            access_name: None,
        }
    }
}

impl PullReplicationAsSink {
    /// Port of `PullReplicationAsSink(database, connectionStringName, hubName)`. Fails when
    /// the database or the connection string name is empty.
    pub fn new(
        database: impl Into<String>,
        connection_string_name: impl Into<String>,
        hub_name: impl Into<String>,
    ) -> Result<Self> {
        let (database, connection_string_name) =
            check_destination(database.into(), connection_string_name.into())?;
        Ok(Self {
            database: Some(database),
            connection_string_name: Some(connection_string_name),
            hub_name: Some(hub_name.into()),
            ..Self::default()
        })
    }

    /// Port of `AssertValidReplication`: the connection string name must be set.
    pub fn assert_valid_replication(&self) -> Result<()> {
        assert_connection_string_name(&self.connection_string_name)
    }

    /// Port of `GetDefaultTaskName` (C#'s `ToString`): the name the server gives a task
    /// without one.
    pub fn default_task_name(&self) -> String {
        let mut name = format!(
            "Replication Sink {}. Hub Task Name: '{}', Connection String: '{}', Mode: '{}'",
            self.describe(),
            self.hub_name.as_deref().unwrap_or_default(),
            self.connection_string_name.as_deref().unwrap_or_default(),
            self.mode
        );
        if let Some(access_name) = self.access_name.as_deref().filter(|a| !a.is_empty()) {
            name.push_str(&format!(", Access Name: '{access_name}'"));
        }
        name
    }

    /// Port of `ToJson`, optionally without `CertificateWithPrivateKey` (what
    /// `UpdatePullReplicationAsSinkOperation` sends to use the server's certificate).
    pub(crate) fn serialize_with<S: Serializer>(
        &self,
        serializer: S,
        with_certificate: bool,
    ) -> std::result::Result<S::Ok, S::Error> {
        let fields = if with_certificate { 16 } else { 15 };
        let mut s = serializer.serialize_struct("PullReplicationAsSink", fields)?;
        s.serialize_field("Database", &self.database)?;
        s.serialize_field("Url", &url_trimmed(&self.url))?;
        s.serialize_field("Disabled", &self.disabled)?;
        s.serialize_field("Type", &self.replication_type)?;
        s.serialize_field("TaskId", &self.task_id)?;
        s.serialize_field("Name", &self.name)?;
        s.serialize_field("MentorNode", &self.mentor_node)?;
        s.serialize_field("PinToMentorNode", &self.pin_to_mentor_node)?;
        s.serialize_field("ConnectionStringName", &self.connection_string_name)?;
        s.serialize_field("Mode", &self.mode)?;
        s.serialize_field("HubName", &self.hub_name)?;
        if with_certificate {
            s.serialize_field(
                "CertificateWithPrivateKey",
                &self.certificate_with_private_key,
            )?;
        }
        s.serialize_field("CertificatePassword", &self.certificate_password)?;
        s.serialize_field("AllowedHubToSinkPaths", &self.allowed_hub_to_sink_paths)?;
        s.serialize_field("AllowedSinkToHubPaths", &self.allowed_sink_to_hub_paths)?;
        s.serialize_field("AccessName", &self.access_name)?;
        s.end()
    }
}

/// Writes the fields in C#'s `ToJson` order. (C#'s `ToJson` also fails without a hub name;
/// [`UpdatePullReplicationAsSinkOperation`](super::UpdatePullReplicationAsSinkOperation)
/// checks that.)
impl Serialize for PullReplicationAsSink {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        self.serialize_with(serializer, true)
    }
}

impl ReplicationNode for PullReplicationAsSink {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_to_hub_to_sink() {
        assert_eq!(
            PullReplicationAsSink::default().mode,
            PullReplicationMode::HUB_TO_SINK
        );
        let read: PullReplicationAsSink = serde_json::from_str(r#"{"HubName":"h"}"#).unwrap();
        assert_eq!(read.mode, PullReplicationMode::HUB_TO_SINK);
        assert_eq!(read.replication_type(), ReplicationType::PullAsSink);
    }

    #[test]
    fn names_itself_like_csharp() {
        let mut sink = PullReplicationAsSink::new("hub-db", "cs", "hub").unwrap();
        sink.url = Some("http://a/".into());
        assert_eq!(
            sink.default_task_name(),
            "Replication Sink [hub-db @ http://a]. Hub Task Name: 'hub', Connection String: 'cs', Mode: 'HubToSink'"
        );
        sink.access_name = Some("x".into());
        assert!(sink.default_task_name().ends_with(", Access Name: 'x'"));
        assert!(PullReplicationAsSink::new("", "cs", "hub").is_err());
    }

    #[test]
    fn secrets_do_not_show_in_debug_output() {
        let mut sink = PullReplicationAsSink::new("hub-db", "cs", "hub").unwrap();
        sink.certificate_with_private_key = Some("PRIVATE-KEY-BASE64".into());
        sink.certificate_password = Some("p4ssw0rd".into());
        let debug = format!("{sink:?}");
        assert!(debug.contains("hub-db"), "{debug}");
        assert!(!debug.contains("PRIVATE-KEY-BASE64"), "{debug}");
        assert!(!debug.contains("p4ssw0rd"), "{debug}");
    }
}
