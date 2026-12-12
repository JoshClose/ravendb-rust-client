//! Port of `Raven.Client/Documents/Operations/Replication/PullReplicationDefinition.cs`
//! (with `PreventDeletionsMode`, in [`flags`](super::PreventDeletionsMode)) and
//! `PullReplicatonDefinitionAndCurrentConnections.cs`.
//!
//! Not ported: the internal `Validate(useSsl)` and `ToPullReplicationAsHub` (the server uses
//! them) and `ToAuditJson`.

use super::{PreventDeletionsMode, PullReplicationMode};
use crate::documents::operations::ongoing_tasks::OngoingTaskPullReplicationAsHub;
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// Port of `PullReplicationDefinition`: a replication hub that sinks pull from (and, with
/// [`PullReplicationMode::SINK_TO_HUB`], push to).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct PullReplicationDefinition {
    /// Port of `Name`: the hub task name. Required.
    #[serde(default)]
    pub name: Option<String>,
    /// Port of `TaskId`: 0 for a new hub, the hub's id to update it.
    #[serde(default)]
    pub task_id: i64,
    /// Port of `Disabled`.
    #[serde(default)]
    pub disabled: bool,
    /// Port of `MentorNode`.
    #[serde(default)]
    pub mentor_node: Option<String>,
    /// Port of `PinToMentorNode`.
    #[serde(default)]
    pub pin_to_mentor_node: bool,
    /// Port of `DelayReplicationFor`: how long changes wait before they are replicated.
    #[serde(default, with = "crate::serde::time_span")]
    pub delay_replication_for: Duration,
    /// Port of `Mode` (`HubToSink` by default).
    #[serde(default = "hub_to_sink")]
    pub mode: PullReplicationMode,
    /// Port of `WithFiltering`: whether each access limits the documents it replicates
    /// (needs a secured server).
    #[serde(default)]
    pub with_filtering: bool,
    /// Port of `PreventDeletionsMode`.
    #[serde(default)]
    pub prevent_deletions_mode: PreventDeletionsMode,
}

fn hub_to_sink() -> PullReplicationMode {
    PullReplicationMode::HUB_TO_SINK
}

impl Default for PullReplicationDefinition {
    fn default() -> Self {
        Self {
            name: None,
            task_id: 0,
            disabled: false,
            mentor_node: None,
            pin_to_mentor_node: false,
            delay_replication_for: Duration::ZERO,
            mode: hub_to_sink(),
            with_filtering: false,
            prevent_deletions_mode: PreventDeletionsMode::NONE,
        }
    }
}

impl PullReplicationDefinition {
    /// Port of `PullReplicationDefinition(name)`: a hub named `name`, with no delay and no
    /// mentor node.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: Some(name.into()),
            ..Self::default()
        }
    }

    /// Port of `PullReplicationDefinition(name, delay, mentor)`.
    pub fn with_delay(
        name: impl Into<String>,
        delay: Duration,
        mentor_node: Option<String>,
    ) -> Self {
        Self {
            delay_replication_for: delay,
            mentor_node,
            ..Self::new(name)
        }
    }
}

/// Port of `PullReplicationDefinitionAndCurrentConnections`: a hub and the sinks connected
/// to it, as `GetPullReplicationHubTasksInfoOperation` returns them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct PullReplicationDefinitionAndCurrentConnections {
    /// Port of `Definition`.
    #[serde(default)]
    pub definition: Option<PullReplicationDefinition>,
    /// Port of `OngoingTasks`: one entry per connected sink.
    #[serde(
        default,
        deserialize_with = "crate::http::server_node::null_as_default"
    )]
    pub ongoing_tasks: Vec<OngoingTaskPullReplicationAsHub>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_follow_csharp() {
        let definition = PullReplicationDefinition::new("hub");
        assert_eq!(definition.mode, PullReplicationMode::HUB_TO_SINK);
        assert_eq!(
            definition.prevent_deletions_mode,
            PreventDeletionsMode::NONE
        );
        let definition =
            PullReplicationDefinition::with_delay("hub", Duration::from_secs(5), Some("A".into()));
        assert_eq!(definition.mentor_node.as_deref(), Some("A"));
        assert_eq!(definition.delay_replication_for, Duration::from_secs(5));
    }

    #[test]
    fn reads_a_hub_with_its_connections() {
        let json = r#"{"Definition":{"Name":"hub","TaskId":5,"Disabled":false,"MentorNode":null,"PinToMentorNode":false,"DelayReplicationFor":"00:00:00","Mode":"HubToSink, SinkToHub","WithFiltering":false,"PreventDeletionsMode":"None"},"OngoingTasks":[{"TaskId":5,"TaskType":"PullReplicationAsHub","TaskName":"hub","DestinationDatabase":"sink","HandlerId":"0f8fad5b-d9cb-469f-a165-70867728950e","LastSentEtag":3}]}"#;
        let read: PullReplicationDefinitionAndCurrentConnections =
            serde_json::from_str(json).unwrap();
        let definition = read.definition.unwrap();
        assert_eq!(definition.task_id, 5);
        assert!(definition.mode.contains(&PullReplicationMode::SINK_TO_HUB));
        assert_eq!(read.ongoing_tasks.len(), 1);
        assert_eq!(
            read.ongoing_tasks[0].destination_database.as_deref(),
            Some("sink")
        );
        let read: PullReplicationDefinitionAndCurrentConnections =
            serde_json::from_str(r#"{"Definition":null,"OngoingTasks":null}"#).unwrap();
        assert!(read.ongoing_tasks.is_empty());
    }
}

#[cfg(test)]
mod server_json_tests {
    use super::*;
    use crate::documents::operations::replication::{ExternalReplication, PullReplicationAsSink};
    use crate::documents::replication::{ReplicationNode, ReplicationType};

    // Database record entries as a 6.2.24 server sent them (keys sorted by the capture).

    #[test]
    fn reads_the_replication_tasks_of_a_database_record() {
        let hubs: Vec<PullReplicationDefinition> = serde_json::from_str(
            r#"[{"DelayReplicationFor":"00:00:00","Disabled":false,"MentorNode":null,"Mode":"HubToSink","Name":"hub","PinToMentorNode":false,"PreventDeletionsMode":"None","TaskId":11,"WithFiltering":false}]"#,
        )
        .unwrap();
        let mut expected = PullReplicationDefinition::new("hub");
        expected.task_id = 11;
        assert_eq!(hubs, [expected]);

        let sinks: Vec<PullReplicationAsSink> = serde_json::from_str(
            r#"[{"AccessName":null,"AllowedHubToSinkPaths":[],"AllowedSinkToHubPaths":[],"CertificatePassword":null,"CertificateWithPrivateKey":null,"ConnectionStringName":"cs","Database":"hub-db","Disabled":false,"HubName":"hub","MentorNode":null,"Mode":"HubToSink","Name":"sink","PinToMentorNode":false,"TaskId":14,"Type":"PullAsSink","Url":null}]"#,
        )
        .unwrap();
        assert_eq!(sinks[0].task_id, 14);
        assert_eq!(sinks[0].hub_name.as_deref(), Some("hub"));
        assert_eq!(sinks[0].allowed_hub_to_sink_paths, Some(Vec::new()));
        assert_eq!(sinks[0].replication_type(), ReplicationType::PullAsSink);

        let external: Vec<ExternalReplication> = serde_json::from_str(
            r#"[{"ConnectionStringName":"cs","Database":"target","DelayReplicationFor":"00:00:00","Disabled":false,"MentorNode":null,"Name":"to target","PinToMentorNode":false,"TaskId":8,"Type":"External","Url":null}]"#,
        )
        .unwrap();
        assert_eq!(external[0].task_id, 8);
        assert_eq!(external[0].database(), Some("target"));
        assert_eq!(external[0].name.as_deref(), Some("to target"));
    }
}
