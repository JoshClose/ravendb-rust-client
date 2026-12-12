//! Port of `Raven.Client/Documents/Operations/OngoingTasks/GetTaskInfoResult.cs`: the
//! information the server reports about an ongoing task, by task type.
//!
//! C#'s abstract `OngoingTask` and its subclasses become the [`OngoingTask`] enum, with one
//! struct per task type; the properties every task has are in [`OngoingTaskCommon`], which
//! each struct flattens and dereferences to. C#'s `ToJson` methods (used by the server) are
//! the `Serialize` impls; their property order is kept.

use crate::documents::data_archival::ArchivedDataProcessingBehavior;
use crate::documents::operations::ai::{EmbeddingsGenerationConfiguration, GenAiConfiguration};
use crate::documents::operations::backups::{BackupType, BackupUploadMode, RetentionPolicy};
use crate::documents::operations::cdc_sink::CdcSinkConfiguration;
use crate::documents::operations::etl::RavenEtlConfiguration;
use crate::documents::operations::etl::elastic_search::ElasticSearchEtlConfiguration;
use crate::documents::operations::etl::olap::OlapEtlConfiguration;
use crate::documents::operations::etl::queue::{QueueBrokerType, QueueEtlConfiguration};
use crate::documents::operations::etl::snowflake::SnowflakeEtlConfiguration;
use crate::documents::operations::etl::sql::SqlEtlConfiguration;
use crate::documents::operations::queue_sink::QueueSinkConfiguration;
use crate::documents::operations::replication::PullReplicationMode;
use crate::util::macros::server_enum;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::ops::Deref;
use std::time::Duration;

server_enum! {
    /// Port of `OngoingTaskType`.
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
        /// `SnowflakeEtl`.
        SnowflakeEtl,
        /// `Backup`: a periodic backup.
        Backup,
        /// `Subscription`: a data subscription.
        Subscription,
        /// `PullReplicationAsHub`.
        PullReplicationAsHub,
        /// `PullReplicationAsSink`.
        PullReplicationAsSink,
        /// `QueueSink`.
        QueueSink,
        /// `CdcSink`.
        CdcSink,
        /// `EmbeddingsGeneration`: an AI task that generates embeddings.
        EmbeddingsGeneration,
        /// `GenAi`: an AI task that processes documents with a chat model.
        GenAi,
    }
}

server_enum! {
    /// Port of `OngoingTaskState`.
    pub enum OngoingTaskState {
        /// `None`.
        None,
        /// `Enabled`.
        Enabled,
        /// `Disabled`.
        Disabled,
        /// `PartiallyEnabled`: some of the task's scripts are disabled.
        PartiallyEnabled,
    }
}

server_enum! {
    /// Port of `OngoingTaskConnectionStatus`.
    pub enum OngoingTaskConnectionStatus {
        /// `None`.
        None,
        /// `Active`.
        Active,
        /// `NotActive`.
        NotActive,
        /// `Reconnect`.
        Reconnect,
        /// `NotOnThisNode`: another node runs the task.
        NotOnThisNode,
    }
}

/// Port of `Raven.Client.ServerWide.Operations.NodeId` (in `DatabasesInfo.cs`): a node of the
/// cluster, as the server reports the node responsible for a task.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct NodeId {
    /// Port of `NodeTag`.
    #[serde(default)]
    pub node_tag: Option<String>,
    /// Port of `NodeUrl`.
    #[serde(default)]
    pub node_url: Option<String>,
    /// Port of `ResponsibleNode`.
    #[serde(default)]
    pub responsible_node: Option<String>,
}

/// The properties of C#'s abstract `OngoingTask`, which every task type has.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct OngoingTaskCommon {
    /// Port of `TaskId`.
    #[serde(default)]
    pub task_id: i64,
    /// Port of `TaskType`.
    #[serde(default)]
    pub task_type: OngoingTaskType,
    /// Port of `ResponsibleNode`: the node running the task.
    #[serde(default)]
    pub responsible_node: Option<NodeId>,
    /// Port of `TaskState`.
    #[serde(default)]
    pub task_state: OngoingTaskState,
    /// Port of `TaskConnectionStatus`.
    #[serde(default)]
    pub task_connection_status: OngoingTaskConnectionStatus,
    /// Port of `TaskName`.
    #[serde(default)]
    pub task_name: Option<String>,
    /// Port of `MentorNode`: the node the task prefers.
    #[serde(default)]
    pub mentor_node: Option<String>,
    /// Port of `PinToMentorNode`: whether the task stays on its mentor node.
    #[serde(default)]
    pub pin_to_mentor_node: bool,
    /// Port of `Error`.
    #[serde(default)]
    pub error: Option<String>,
}

/// Implements `Deref<Target = OngoingTaskCommon>` for task structs that flatten `common`.
macro_rules! deref_common {
    ($($name:ident),+) => {
        $(impl Deref for $name {
            type Target = OngoingTaskCommon;

            fn deref(&self) -> &OngoingTaskCommon {
                &self.common
            }
        })+
    };
}

/// Port of `OngoingTaskSubscription`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct OngoingTaskSubscription {
    /// The properties every task has.
    #[serde(flatten)]
    pub common: OngoingTaskCommon,
    /// Port of `Query`: the subscription's RQL.
    #[serde(default)]
    pub query: Option<String>,
    /// Port of `SubscriptionName`.
    #[serde(default)]
    pub subscription_name: Option<String>,
    /// Port of `SubscriptionId`.
    #[serde(default)]
    pub subscription_id: i64,
    /// Port of `ArchivedDataProcessingBehavior`.
    #[serde(default)]
    pub archived_data_processing_behavior: Option<ArchivedDataProcessingBehavior>,
    /// Port of `ChangeVectorForNextBatchStartingPoint`.
    #[serde(default)]
    pub change_vector_for_next_batch_starting_point: Option<String>,
    /// Port of `ChangeVectorForNextBatchStartingPointPerShard`.
    #[serde(default)]
    pub change_vector_for_next_batch_starting_point_per_shard: Option<HashMap<String, String>>,
    /// Port of `LastBatchAckTime`.
    #[serde(default, with = "crate::serde::date_time::option")]
    pub last_batch_ack_time: Option<DateTime<Utc>>,
    /// Port of `Disabled`.
    #[serde(default)]
    pub disabled: bool,
    /// Port of `LastClientConnectionTime`.
    #[serde(default, with = "crate::serde::date_time::option")]
    pub last_client_connection_time: Option<DateTime<Utc>>,
}

/// Port of `OngoingTaskReplication`: an external replication task.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct OngoingTaskReplication {
    /// The properties every task has.
    #[serde(flatten)]
    pub common: OngoingTaskCommon,
    /// Port of `FromToString`.
    #[serde(default)]
    pub from_to_string: Option<String>,
    /// Port of `DestinationUrl`.
    #[serde(default)]
    pub destination_url: Option<String>,
    /// Port of `TopologyDiscoveryUrls`.
    #[serde(default)]
    pub topology_discovery_urls: Option<Vec<String>>,
    /// Port of `DestinationDatabase`.
    #[serde(default)]
    pub destination_database: Option<String>,
    /// Port of `ConnectionStringName`.
    #[serde(default)]
    pub connection_string_name: Option<String>,
    /// Port of `DelayReplicationFor`.
    #[serde(default, with = "crate::serde::time_span")]
    pub delay_replication_for: Duration,
    /// Port of `LastAcceptedChangeVectorFromDestination`.
    #[serde(default)]
    pub last_accepted_change_vector_from_destination: Option<String>,
    /// Port of `SourceDatabaseChangeVector`.
    #[serde(default)]
    pub source_database_change_vector: Option<String>,
    /// Port of `LastSentEtag`.
    #[serde(default)]
    pub last_sent_etag: i64,
    /// Port of `LastDatabaseEtag`.
    #[serde(default)]
    pub last_database_etag: i64,
}

/// Port of `OngoingTaskPullReplicationAsHub`: a sink connected to a hub defined on this
/// database.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct OngoingTaskPullReplicationAsHub {
    /// The properties every task has.
    #[serde(flatten)]
    pub common: OngoingTaskCommon,
    /// Port of `FromToString`.
    #[serde(default)]
    pub from_to_string: Option<String>,
    /// Port of `DestinationUrl`.
    #[serde(default)]
    pub destination_url: Option<String>,
    /// Port of `DestinationDatabase`.
    #[serde(default)]
    pub destination_database: Option<String>,
    /// Port of `DelayReplicationFor`.
    #[serde(default, with = "crate::serde::time_span")]
    pub delay_replication_for: Duration,
    /// Port of `HandlerId`.
    #[serde(default)]
    pub handler_id: Option<String>,
    /// Port of `LastAcceptedChangeVectorFromDestination`.
    #[serde(default)]
    pub last_accepted_change_vector_from_destination: Option<String>,
    /// Port of `SourceDatabaseChangeVector`.
    #[serde(default)]
    pub source_database_change_vector: Option<String>,
    /// Port of `LastSentEtag`.
    #[serde(default)]
    pub last_sent_etag: i64,
    /// Port of `LastDatabaseEtag`.
    #[serde(default)]
    pub last_database_etag: i64,
}

/// Port of `OngoingTaskPullReplicationAsSink`: this database pulls from (or pushes to) a hub.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct OngoingTaskPullReplicationAsSink {
    /// The properties every task has.
    #[serde(flatten)]
    pub common: OngoingTaskCommon,
    /// Port of `DestinationUrl`: the hub's URL.
    #[serde(default)]
    pub destination_url: Option<String>,
    /// Port of `TopologyDiscoveryUrls`.
    #[serde(default)]
    pub topology_discovery_urls: Option<Vec<String>>,
    /// Port of `DestinationDatabase`: the hub's database.
    #[serde(default)]
    pub destination_database: Option<String>,
    /// Port of `HubName`.
    #[serde(default)]
    pub hub_name: Option<String>,
    /// Port of `Mode`.
    #[serde(default)]
    pub mode: PullReplicationMode,
    /// Port of `ConnectionStringName`.
    #[serde(default)]
    pub connection_string_name: Option<String>,
    /// Port of `CertificatePublicKey`.
    #[serde(default)]
    pub certificate_public_key: Option<String>,
    /// Port of `AccessName`.
    #[serde(default)]
    pub access_name: Option<String>,
    /// Port of `AllowedHubToSinkPaths`.
    #[serde(default)]
    pub allowed_hub_to_sink_paths: Option<Vec<String>>,
    /// Port of `AllowedSinkToHubPaths`.
    #[serde(default)]
    pub allowed_sink_to_hub_paths: Option<Vec<String>>,
    /// Port of `HubCursor`: how far the hub has sent (7.2).
    #[serde(default)]
    pub hub_cursor: Option<String>,
    /// Port of `SinkCursor`: how far the sink has sent (7.2).
    #[serde(default)]
    pub sink_cursor: Option<String>,
}

/// Port of `OngoingTaskRavenEtl`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct OngoingTaskRavenEtl {
    /// The properties every task has.
    #[serde(flatten)]
    pub common: OngoingTaskCommon,
    /// Port of `DestinationUrl`.
    #[serde(default)]
    pub destination_url: Option<String>,
    /// Port of `DestinationDatabase`.
    #[serde(default)]
    pub destination_database: Option<String>,
    /// Port of `ConnectionStringName`.
    #[serde(default)]
    pub connection_string_name: Option<String>,
    /// Port of `TopologyDiscoveryUrls`.
    #[serde(default)]
    pub topology_discovery_urls: Option<Vec<String>>,
    /// Port of `Configuration`.
    #[serde(default)]
    pub configuration: Option<RavenEtlConfiguration>,
}

/// Port of `OngoingTaskSqlEtl`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct OngoingTaskSqlEtl {
    /// The properties every task has.
    #[serde(flatten)]
    pub common: OngoingTaskCommon,
    /// Port of `DestinationServer`.
    #[serde(default)]
    pub destination_server: Option<String>,
    /// Port of `DestinationDatabase`.
    #[serde(default)]
    pub destination_database: Option<String>,
    /// Port of `ConnectionStringName`.
    #[serde(default)]
    pub connection_string_name: Option<String>,
    /// Port of `ConnectionStringDefined`.
    #[serde(default)]
    pub connection_string_defined: bool,
    /// Port of `Configuration`.
    #[serde(default)]
    pub configuration: Option<SqlEtlConfiguration>,
}

/// Port of `OngoingTaskOlapEtl`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct OngoingTaskOlapEtl {
    /// The properties every task has.
    #[serde(flatten)]
    pub common: OngoingTaskCommon,
    /// Port of `ConnectionStringName`.
    #[serde(default)]
    pub connection_string_name: Option<String>,
    /// Port of `Destination`.
    #[serde(default)]
    pub destination: Option<String>,
    /// Port of `Configuration`.
    #[serde(default)]
    pub configuration: Option<OlapEtlConfiguration>,
}

/// Port of `OngoingTaskElasticSearchEtl`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct OngoingTaskElasticSearchEtl {
    /// The properties every task has.
    #[serde(flatten)]
    pub common: OngoingTaskCommon,
    /// Port of `ConnectionStringName`.
    #[serde(default)]
    pub connection_string_name: Option<String>,
    /// Port of `NodesUrls`.
    #[serde(default)]
    pub nodes_urls: Option<Vec<String>>,
    /// Port of `Configuration`.
    #[serde(default)]
    pub configuration: Option<ElasticSearchEtlConfiguration>,
}

/// Port of `OngoingTaskQueueEtl`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct OngoingTaskQueueEtl {
    /// The properties every task has.
    #[serde(flatten)]
    pub common: OngoingTaskCommon,
    /// Port of `BrokerType`.
    #[serde(default)]
    pub broker_type: QueueBrokerType,
    /// Port of `ConnectionStringName`.
    #[serde(default)]
    pub connection_string_name: Option<String>,
    /// Port of `Url`.
    #[serde(default)]
    pub url: Option<String>,
    /// Port of `Configuration`.
    #[serde(default)]
    pub configuration: Option<QueueEtlConfiguration>,
}

/// Port of `OngoingTaskBackup`: a periodic backup.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct OngoingTaskBackup {
    /// The properties every task has.
    #[serde(flatten)]
    pub common: OngoingTaskCommon,
    /// Port of `BackupType`.
    #[serde(default)]
    pub backup_type: BackupType,
    /// Port of `BackupDestinations`: the destinations, by name (`Local`, `S3`, …).
    #[serde(default, deserialize_with = "null_as_default")]
    pub backup_destinations: Vec<String>,
    /// Port of `LastFullBackup`.
    #[serde(default, with = "crate::serde::date_time::option")]
    pub last_full_backup: Option<DateTime<Utc>>,
    /// Port of `LastIncrementalBackup`.
    #[serde(default, with = "crate::serde::date_time::option")]
    pub last_incremental_backup: Option<DateTime<Utc>>,
    /// Port of `OnGoingBackup`: the backup running now, if any.
    #[serde(default)]
    pub on_going_backup: Option<RunningBackup>,
    /// Port of `NextBackup`.
    #[serde(default)]
    pub next_backup: Option<NextBackup>,
    /// Port of `RetentionPolicy`.
    #[serde(default)]
    pub retention_policy: Option<RetentionPolicy>,
    /// Port of `IsEncrypted`.
    #[serde(default)]
    pub is_encrypted: bool,
    /// Port of `LastExecutingNodeTag`.
    #[serde(default)]
    pub last_executing_node_tag: Option<String>,
    /// Port of `FullBackupFrequency` (a cron expression).
    #[serde(default)]
    pub full_backup_frequency: Option<String>,
    /// Port of `IncrementalBackupFrequency` (a cron expression).
    #[serde(default)]
    pub incremental_backup_frequency: Option<String>,
    /// Port of `BackupUploadMode`.
    #[serde(default)]
    pub backup_upload_mode: BackupUploadMode,
    /// Port of `HasCloudBackup`.
    #[serde(default)]
    pub has_cloud_backup: bool,
}

/// Port of `OngoingTaskQueueSink`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct OngoingTaskQueueSink {
    /// The properties every task has.
    #[serde(flatten)]
    pub common: OngoingTaskCommon,
    /// Port of `BrokerType`.
    #[serde(default)]
    pub broker_type: QueueBrokerType,
    /// Port of `ConnectionStringName`.
    #[serde(default)]
    pub connection_string_name: Option<String>,
    /// Port of `Url`.
    #[serde(default)]
    pub url: Option<String>,
    /// Port of `Configuration`.
    #[serde(default)]
    pub configuration: Option<QueueSinkConfiguration>,
}

/// Port of `OngoingTaskSnowflakeEtl`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct OngoingTaskSnowflakeEtl {
    /// The properties every task has.
    #[serde(flatten)]
    pub common: OngoingTaskCommon,
    /// Port of `ConnectionStringName`.
    #[serde(default)]
    pub connection_string_name: Option<String>,
    /// Port of `ConnectionString`.
    #[serde(default)]
    pub connection_string: Option<String>,
    /// Port of `Configuration`.
    #[serde(default)]
    pub configuration: Option<SnowflakeEtlConfiguration>,
}

/// Port of `EmbeddingsGeneration` (C#'s name for the task information of an embeddings
/// generation task).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct OngoingTaskEmbeddingsGeneration {
    /// The properties every task has.
    #[serde(flatten)]
    pub common: OngoingTaskCommon,
    /// Port of `ConnectionStringName`.
    #[serde(default)]
    pub connection_string_name: Option<String>,
    /// Port of `Configuration`.
    #[serde(default)]
    pub configuration: Option<EmbeddingsGenerationConfiguration>,
}

/// Port of `GenAi` (C#'s name for the task information of a GenAI task).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct OngoingTaskGenAi {
    /// The properties every task has.
    #[serde(flatten)]
    pub common: OngoingTaskCommon,
    /// Port of `ConnectionStringName`.
    #[serde(default)]
    pub connection_string_name: Option<String>,
    /// Port of `Configuration`.
    #[serde(default)]
    pub configuration: Option<GenAiConfiguration>,
    /// Port of `ChangeVector`: where the task is.
    #[serde(default)]
    pub change_vector: Option<String>,
}

/// Port of `OngoingTaskCdcSink`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct OngoingTaskCdcSink {
    /// The properties every task has.
    #[serde(flatten)]
    pub common: OngoingTaskCommon,
    /// Port of `ConnectionStringName`.
    #[serde(default)]
    pub connection_string_name: Option<String>,
    /// Port of `FactoryName`: the source's ADO.NET provider.
    #[serde(default)]
    pub factory_name: Option<String>,
    /// Port of `Configuration`.
    #[serde(default)]
    pub configuration: Option<CdcSinkConfiguration>,
    /// Port of `LastBatchTime`: when the last batch completed (UTC).
    #[serde(default, with = "crate::serde::date_time::option")]
    pub last_batch_time: Option<DateTime<Utc>>,
    /// Port of `LastCheckpoint`: the last persisted LSN or GTID.
    #[serde(default)]
    pub last_checkpoint: Option<String>,
    /// Port of `SecondsSinceLastBatch`.
    #[serde(default)]
    pub seconds_since_last_batch: Option<f64>,
    /// Port of `LastActivityTime`: the last activity of the source (UTC).
    #[serde(default, with = "crate::serde::date_time::option")]
    pub last_activity_time: Option<DateTime<Utc>>,
    /// Port of `SecondsSinceLastActivity`.
    #[serde(default)]
    pub seconds_since_last_activity: Option<f64>,
    /// Port of `HealthIssue`: what is wrong, when something is.
    #[serde(default)]
    pub health_issue: Option<String>,
}

deref_common!(
    OngoingTaskSnowflakeEtl,
    OngoingTaskEmbeddingsGeneration,
    OngoingTaskGenAi,
    OngoingTaskCdcSink,
    OngoingTaskSubscription,
    OngoingTaskReplication,
    OngoingTaskPullReplicationAsHub,
    OngoingTaskPullReplicationAsSink,
    OngoingTaskRavenEtl,
    OngoingTaskSqlEtl,
    OngoingTaskOlapEtl,
    OngoingTaskElasticSearchEtl,
    OngoingTaskQueueEtl,
    OngoingTaskBackup,
    OngoingTaskQueueSink
);

/// Port of C#'s abstract `OngoingTask`: an ongoing task of any type, as
/// [`GetOngoingTaskInfoOperation`](super::GetOngoingTaskInfoOperation) returns it.
///
/// Every variant dereferences to [`OngoingTaskCommon`]; [`OngoingTask::common`] gives it for
/// any variant. Deserializing picks the variant from the `TaskType` property.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
#[non_exhaustive]
pub enum OngoingTask {
    /// `OngoingTaskReplication`.
    Replication(OngoingTaskReplication),
    /// `OngoingTaskRavenEtl`.
    RavenEtl(OngoingTaskRavenEtl),
    /// `OngoingTaskSqlEtl`.
    SqlEtl(OngoingTaskSqlEtl),
    /// `OngoingTaskOlapEtl`.
    OlapEtl(OngoingTaskOlapEtl),
    /// `OngoingTaskElasticSearchEtl`.
    ElasticSearchEtl(OngoingTaskElasticSearchEtl),
    /// `OngoingTaskQueueEtl`.
    QueueEtl(OngoingTaskQueueEtl),
    /// `OngoingTaskBackup`.
    Backup(OngoingTaskBackup),
    /// `OngoingTaskSubscription`.
    Subscription(OngoingTaskSubscription),
    /// `OngoingTaskPullReplicationAsHub`.
    PullReplicationAsHub(OngoingTaskPullReplicationAsHub),
    /// `OngoingTaskPullReplicationAsSink`.
    PullReplicationAsSink(OngoingTaskPullReplicationAsSink),
    /// `OngoingTaskQueueSink`.
    QueueSink(OngoingTaskQueueSink),
    /// `OngoingTaskSnowflakeEtl`.
    SnowflakeEtl(OngoingTaskSnowflakeEtl),
    /// `OngoingTaskCdcSink`.
    CdcSink(OngoingTaskCdcSink),
    /// `EmbeddingsGeneration`.
    EmbeddingsGeneration(OngoingTaskEmbeddingsGeneration),
    /// `GenAi`.
    GenAi(OngoingTaskGenAi),
}

impl OngoingTask {
    /// The properties every task has.
    pub fn common(&self) -> &OngoingTaskCommon {
        match self {
            OngoingTask::Replication(task) => &task.common,
            OngoingTask::RavenEtl(task) => &task.common,
            OngoingTask::SqlEtl(task) => &task.common,
            OngoingTask::OlapEtl(task) => &task.common,
            OngoingTask::ElasticSearchEtl(task) => &task.common,
            OngoingTask::QueueEtl(task) => &task.common,
            OngoingTask::Backup(task) => &task.common,
            OngoingTask::Subscription(task) => &task.common,
            OngoingTask::PullReplicationAsHub(task) => &task.common,
            OngoingTask::PullReplicationAsSink(task) => &task.common,
            OngoingTask::QueueSink(task) => &task.common,
            OngoingTask::SnowflakeEtl(task) => &task.common,
            OngoingTask::CdcSink(task) => &task.common,
            OngoingTask::EmbeddingsGeneration(task) => &task.common,
            OngoingTask::GenAi(task) => &task.common,
        }
    }

    /// Port of `TaskId`.
    pub fn task_id(&self) -> i64 {
        self.common().task_id
    }

    /// Port of `TaskName`.
    pub fn task_name(&self) -> Option<&str> {
        self.common().task_name.as_deref()
    }

    /// Port of `TaskType`: the variant's type.
    pub fn task_type(&self) -> OngoingTaskType {
        match self {
            OngoingTask::Replication(_) => OngoingTaskType::Replication,
            OngoingTask::RavenEtl(_) => OngoingTaskType::RavenEtl,
            OngoingTask::SqlEtl(_) => OngoingTaskType::SqlEtl,
            OngoingTask::OlapEtl(_) => OngoingTaskType::OlapEtl,
            OngoingTask::ElasticSearchEtl(_) => OngoingTaskType::ElasticSearchEtl,
            OngoingTask::QueueEtl(_) => OngoingTaskType::QueueEtl,
            OngoingTask::Backup(_) => OngoingTaskType::Backup,
            OngoingTask::Subscription(_) => OngoingTaskType::Subscription,
            OngoingTask::PullReplicationAsHub(_) => OngoingTaskType::PullReplicationAsHub,
            OngoingTask::PullReplicationAsSink(_) => OngoingTaskType::PullReplicationAsSink,
            OngoingTask::QueueSink(_) => OngoingTaskType::QueueSink,
            OngoingTask::SnowflakeEtl(_) => OngoingTaskType::SnowflakeEtl,
            OngoingTask::CdcSink(_) => OngoingTaskType::CdcSink,
            OngoingTask::EmbeddingsGeneration(_) => OngoingTaskType::EmbeddingsGeneration,
            OngoingTask::GenAi(_) => OngoingTaskType::GenAi,
        }
    }

    /// Port of `TaskState`.
    pub fn task_state(&self) -> &OngoingTaskState {
        &self.common().task_state
    }

    /// Reads a task of the given type from JSON, as C#'s `GetOngoingTaskInfoCommand` does: the
    /// requested type picks the struct, whatever `TaskType` the JSON names.
    pub fn from_json_as(
        task_type: &OngoingTaskType,
        json: &[u8],
    ) -> crate::exceptions::Result<OngoingTask> {
        // Through a `Value`, which keeps the last of repeated properties: the server writes
        // `MentorNode` and `PinToMentorNode` twice for a sink (`OngoingTaskPullReplicationAsSink
        // .ToJson` sets them again after the base class did).
        fn read<T: serde::de::DeserializeOwned>(json: &[u8]) -> crate::exceptions::Result<T> {
            serde_json::from_slice::<serde_json::Value>(json)
                .and_then(serde_json::from_value)
                .map_err(|e| {
                    crate::exceptions::Error::deserialization("the ongoing task information", e)
                })
        }
        Ok(match task_type {
            OngoingTaskType::Replication => OngoingTask::Replication(read(json)?),
            OngoingTaskType::RavenEtl => OngoingTask::RavenEtl(read(json)?),
            OngoingTaskType::SqlEtl => OngoingTask::SqlEtl(read(json)?),
            OngoingTaskType::OlapEtl => OngoingTask::OlapEtl(read(json)?),
            OngoingTaskType::ElasticSearchEtl => OngoingTask::ElasticSearchEtl(read(json)?),
            OngoingTaskType::QueueEtl => OngoingTask::QueueEtl(read(json)?),
            OngoingTaskType::Backup => OngoingTask::Backup(read(json)?),
            OngoingTaskType::Subscription => OngoingTask::Subscription(read(json)?),
            OngoingTaskType::PullReplicationAsHub => OngoingTask::PullReplicationAsHub(read(json)?),
            OngoingTaskType::PullReplicationAsSink => {
                OngoingTask::PullReplicationAsSink(read(json)?)
            }
            OngoingTaskType::QueueSink => OngoingTask::QueueSink(read(json)?),
            OngoingTaskType::SnowflakeEtl => OngoingTask::SnowflakeEtl(read(json)?),
            OngoingTaskType::CdcSink => OngoingTask::CdcSink(read(json)?),
            OngoingTaskType::EmbeddingsGeneration => OngoingTask::EmbeddingsGeneration(read(json)?),
            OngoingTaskType::GenAi => OngoingTask::GenAi(read(json)?),
            OngoingTaskType::Unknown(name) => {
                return Err(crate::exceptions::Error::not_supported(format!(
                    "Unknown task type: {name}"
                )));
            }
        })
    }
}

impl<'de> Deserialize<'de> for OngoingTask {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = serde_json::Value::deserialize(deserializer)?;
        let task_type = value
            .get("TaskType")
            .and_then(serde_json::Value::as_str)
            .map(|name| OngoingTaskType::from(name.to_owned()))
            .ok_or_else(|| serde::de::Error::missing_field("TaskType"))?;
        let json = serde_json::to_vec(&value).map_err(serde::de::Error::custom)?;
        OngoingTask::from_json_as(&task_type, &json).map_err(serde::de::Error::custom)
    }
}

/// Port of `ModifyOngoingTaskResult`: what the server returns when a task is added, changed,
/// toggled or deleted.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct ModifyOngoingTaskResult {
    /// Port of `TaskId`.
    #[serde(default)]
    pub task_id: i64,
    /// Port of `RaftCommandIndex`: the Raft index of the change.
    #[serde(default)]
    pub raft_command_index: i64,
    /// Port of `ResponsibleNode`: the node that runs the task.
    #[serde(default)]
    pub responsible_node: Option<String>,
}

/// Port of `RunningBackup`: a backup that is running now.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct RunningBackup {
    /// Port of `StartTime`.
    #[serde(default, with = "crate::serde::date_time::option")]
    pub start_time: Option<DateTime<Utc>>,
    /// Port of `IsFull`.
    #[serde(default)]
    pub is_full: bool,
    /// Port of `RunningBackupTaskId`.
    #[serde(default)]
    pub running_backup_task_id: i64,
}

/// Port of `NextBackup`: when a periodic backup runs next.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct NextBackup {
    /// Port of `TimeSpan`: the time left until the backup. A `TimeDelta` because the server
    /// can report an overdue backup with a negative value.
    #[serde(default, with = "signed_time_span")]
    pub time_span: chrono::TimeDelta,
    /// Port of `DateTime`: when the backup runs.
    #[serde(with = "crate::serde::date_time")]
    pub date_time: DateTime<Utc>,
    /// Port of `IsFull`.
    #[serde(default)]
    pub is_full: bool,
    /// Port of `OriginalBackupTime`: the time the backup was due before it was delayed.
    #[serde(default, with = "crate::serde::date_time::option")]
    pub original_backup_time: Option<DateTime<Utc>>,
}

/// A .NET `TimeSpan` that may be negative, as a `chrono::TimeDelta` (`-` followed by the
/// constant format).
fn null_as_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    crate::http::server_node::null_as_default(deserializer)
}

pub(crate) mod signed_time_span {
    use serde::{Deserialize, Deserializer, Serializer};
    use std::time::Duration;

    pub(crate) fn serialize<S: Serializer>(
        value: &chrono::TimeDelta,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        let magnitude = value.abs().to_std().unwrap_or(Duration::ZERO);
        let text = crate::serde::format_time_span(&magnitude);
        if *value < chrono::TimeDelta::zero() {
            serializer.serialize_str(&format!("-{text}"))
        } else {
            serializer.serialize_str(&text)
        }
    }

    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<chrono::TimeDelta, D::Error> {
        let text = String::deserialize(deserializer)?;
        let trimmed = text.trim();
        let (negative, magnitude) = match trimmed.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, trimmed),
        };
        let duration =
            crate::serde::parse_time_span(magnitude).map_err(serde::de::Error::custom)?;
        let delta = chrono::TimeDelta::from_std(duration).map_err(serde::de::Error::custom)?;
        Ok(if negative { -delta } else { delta })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A response captured from a 6.2.24 server (`tests/fixtures/ongoing_tasks/responses`).
    fn captured(case: &str) -> String {
        let cases: serde_json::Map<String, serde_json::Value> = serde_json::from_str(include_str!(
            "../../../../tests/fixtures/ongoing_tasks/responses/ongoing_tasks.json"
        ))
        .unwrap();
        cases[case].as_str().unwrap().to_owned()
    }

    /// Reads the captured response as the given type, and checks that what the client writes
    /// reads back the same.
    fn read_captured(case: &str, task_type: OngoingTaskType) -> OngoingTask {
        let json = captured(case);
        let task = OngoingTask::from_json_as(&task_type, json.as_bytes()).unwrap();
        assert_eq!(task.task_type(), task_type, "{case}");
        assert_eq!(serde_json::from_str::<OngoingTask>(&json).unwrap(), task);
        let written = serde_json::to_string(&task).unwrap();
        assert_eq!(serde_json::from_str::<OngoingTask>(&written).unwrap(), task);
        task
    }

    #[test]
    fn reads_every_task_type_from_the_server() {
        let OngoingTask::Backup(backup) = read_captured("backup", OngoingTaskType::Backup) else {
            panic!()
        };
        assert_eq!(backup.task_name.as_deref(), Some("backup"));
        assert_eq!(backup.backup_destinations, ["Local"]);
        assert_eq!(
            backup.task_connection_status,
            OngoingTaskConnectionStatus::NotOnThisNode
        );
        let next = backup.next_backup.as_ref().unwrap();
        assert!(next.is_full);
        assert!(next.time_span > chrono::TimeDelta::zero());
        assert_eq!(
            backup
                .retention_policy
                .as_ref()
                .unwrap()
                .minimum_backup_age_to_keep,
            Some(Duration::from_secs(90_000))
        );

        let OngoingTask::Replication(replication) =
            read_captured("replication", OngoingTaskType::Replication)
        else {
            panic!()
        };
        assert_eq!(replication.destination_database.as_deref(), Some("dst"));
        assert_eq!(replication.delay_replication_for, Duration::from_secs(300));

        let OngoingTask::PullReplicationAsSink(sink) =
            read_captured("sink", OngoingTaskType::PullReplicationAsSink)
        else {
            panic!()
        };
        assert_eq!(sink.hub_name.as_deref(), Some("hub"));
        assert!(sink.error.as_deref().unwrap().contains("isn't defined"));

        let OngoingTask::RavenEtl(raven) = read_captured("raven_etl", OngoingTaskType::RavenEtl)
        else {
            panic!()
        };
        assert_eq!(raven.connection_string_name.as_deref(), Some("raven"));
        assert_eq!(raven.configuration.unwrap().transforms.len(), 1);

        let OngoingTask::SqlEtl(sql) = read_captured("sql_etl", OngoingTaskType::SqlEtl) else {
            panic!()
        };
        assert!(sql.connection_string_defined);
        assert_eq!(sql.destination_server.as_deref(), Some("localhost"));
        assert_eq!(sql.configuration.unwrap().sql_tables.len(), 1);

        let OngoingTask::OlapEtl(olap) = read_captured("olap_etl", OngoingTaskType::OlapEtl) else {
            panic!()
        };
        assert_eq!(
            olap.destination.as_deref(),
            Some("Local-destination@/tmp/olap")
        );
        assert_eq!(
            olap.configuration.unwrap().run_frequency.as_deref(),
            Some("0 * * * *")
        );

        let OngoingTask::ElasticSearchEtl(elastic) =
            read_captured("elastic_search_etl", OngoingTaskType::ElasticSearchEtl)
        else {
            panic!()
        };
        assert_eq!(
            elastic.nodes_urls.as_deref(),
            Some(&["https://127.0.0.1:8080".to_owned()][..])
        );
        assert_eq!(elastic.configuration.unwrap().elastic_indexes.len(), 1);

        let OngoingTask::QueueEtl(queue) = read_captured("queue_etl", OngoingTaskType::QueueEtl)
        else {
            panic!()
        };
        assert_eq!(queue.broker_type, QueueBrokerType::Kafka);
        assert_eq!(queue.url.as_deref(), Some("localhost:9092"));
        assert_eq!(queue.configuration.unwrap().queues.len(), 1);

        let OngoingTask::QueueSink(sink) = read_captured("queue_sink", OngoingTaskType::QueueSink)
        else {
            panic!()
        };
        assert_eq!(sink.task_state, OngoingTaskState::Disabled);
        assert_eq!(sink.configuration.unwrap().scripts.len(), 1);

        let OngoingTask::Subscription(subscription) =
            read_captured("subscription", OngoingTaskType::Subscription)
        else {
            panic!()
        };
        assert_eq!(
            subscription.subscription_name.as_deref(),
            Some("subscription")
        );
        assert_eq!(subscription.subscription_id, subscription.task_id);
        assert_eq!(
            subscription.archived_data_processing_behavior,
            Some(ArchivedDataProcessingBehavior::ExcludeArchived)
        );
    }

    #[test]
    fn reads_a_hub_with_its_connections_from_the_server() {
        let read: crate::documents::operations::replication::PullReplicationDefinitionAndCurrentConnections =
            serde_json::from_str(&captured("hub")).unwrap();
        let definition = read.definition.unwrap();
        assert_eq!(definition.name.as_deref(), Some("hub"));
        assert_eq!(definition.mode, PullReplicationMode::HUB_TO_SINK);
        assert!(read.ongoing_tasks.is_empty());
    }

    /// The server repeats `MentorNode` and `PinToMentorNode` for a sink (seen from 6.2 and
    /// 7.2 servers); the last value wins, as when C# reads the response.
    #[test]
    fn reads_a_sink_with_repeated_properties() {
        let json = br#"{"TaskId":12,"TaskType":"PullReplicationAsSink","ResponsibleNode":{"NodeTag":"A","NodeUrl":"http://127.0.0.1:8080","ResponsibleNode":null},"TaskState":"Enabled","TaskConnectionStatus":"Active","TaskName":"sink","MentorNode":null,"PinToMentorNode":false,"Error":null,"DestinationUrl":"http://hub:8080","TopologyDiscoveryUrls":["http://hub:8080"],"DestinationDatabase":"hub","HubName":"hub","Mode":"HubToSink","ConnectionStringName":"cs","CertificatePublicKey":null,"AccessName":null,"AllowedHubToSinkPaths":null,"AllowedSinkToHubPaths":null,"MentorNode":"B","PinToMentorNode":true}"#;
        let task =
            OngoingTask::from_json_as(&OngoingTaskType::PullReplicationAsSink, json).unwrap();
        let OngoingTask::PullReplicationAsSink(sink) = &task else {
            panic!("{task:?}");
        };
        assert_eq!(sink.hub_name.as_deref(), Some("hub"));
        assert_eq!(sink.mode, PullReplicationMode::HUB_TO_SINK);
        assert_eq!(sink.mentor_node.as_deref(), Some("B"));
        assert!(sink.pin_to_mentor_node);
        let read: OngoingTask = serde_json::from_slice(json).unwrap();
        assert_eq!(read, task);
    }

    #[test]
    fn reads_a_replication_task() {
        let json = r#"{"TaskId":7,"TaskType":"Replication","ResponsibleNode":{"NodeTag":"A","NodeUrl":"http://127.0.0.1:8080","ResponsibleNode":null},"TaskState":"Enabled","TaskConnectionStatus":"Active","TaskName":"to-b","MentorNode":null,"PinToMentorNode":false,"Error":null,"FromToString":"x","DestinationUrl":"http://b:8080","TopologyDiscoveryUrls":["http://b:8080"],"DestinationDatabase":"b","ConnectionStringName":"cs","DelayReplicationFor":"00:05:00","LastAcceptedChangeVectorFromDestination":null,"SourceDatabaseChangeVector":"A:1-x","LastSentEtag":3,"LastDatabaseEtag":4,"Later":true}"#;
        let task: OngoingTaskReplication = serde_json::from_str(json).unwrap();
        assert_eq!(task.task_id, 7);
        assert_eq!(task.task_type, OngoingTaskType::Replication);
        assert_eq!(task.task_state, OngoingTaskState::Enabled);
        assert_eq!(
            task.task_connection_status,
            OngoingTaskConnectionStatus::Active
        );
        assert_eq!(
            task.responsible_node.as_ref().unwrap().node_tag.as_deref(),
            Some("A")
        );
        assert_eq!(task.delay_replication_for, Duration::from_secs(300));
        assert_eq!(task.last_database_etag, 4);
        // Serialization keeps C#'s ToJson order and writes nulls.
        let written = serde_json::to_string(&task).unwrap();
        assert!(
            written.starts_with(
                r#"{"TaskId":7,"TaskType":"Replication","ResponsibleNode":{"NodeTag":"A""#
            ),
            "{written}"
        );
        assert!(
            written.ends_with(r#""LastSentEtag":3,"LastDatabaseEtag":4}"#),
            "{written}"
        );
    }

    #[test]
    fn next_backup_time_spans_can_be_negative() {
        let json = r#"{"TimeSpan":"-00:00:01.5000000","DateTime":"2026-12-11T10:15:30.0000000Z","IsFull":true,"OriginalBackupTime":null}"#;
        let next: NextBackup = serde_json::from_str(json).unwrap();
        assert_eq!(next.time_span, -chrono::TimeDelta::milliseconds(1500));
        assert!(next.is_full);
        assert_eq!(serde_json::to_string(&next).unwrap(), json);
        let next: NextBackup = serde_json::from_str(
            r#"{"TimeSpan":"1.02:03:04","DateTime":"2026-12-11T10:15:30Z","IsFull":false}"#,
        )
        .unwrap();
        assert_eq!(
            next.time_span,
            chrono::TimeDelta::seconds(86_400 + 2 * 3600 + 3 * 60 + 4)
        );
    }

    #[test]
    fn reads_a_modify_result() {
        let result: ModifyOngoingTaskResult =
            serde_json::from_str(r#"{"TaskId":5,"RaftCommandIndex":12,"ResponsibleNode":"A"}"#)
                .unwrap();
        assert_eq!(result.task_id, 5);
        assert_eq!(result.raft_command_index, 12);
        assert_eq!(result.responsible_node.as_deref(), Some("A"));
    }

    /// Ported from the Java client's `SnowflakeEtlTest.canDeserializeOngoingTask` (MIT).
    #[test]
    fn reads_a_snowflake_etl_task() {
        let json = br#"{"TaskType":"SnowflakeEtl","TaskId":7,"TaskName":"snowflake-etl","ConnectionStringName":"snowflake-cs","ConnectionString":"account=acc;","Configuration":{"Name":"snowflake-etl","CommandTimeout":30,"SnowflakeTables":[{"TableName":"Orders","DocumentIdColumn":"Id","InsertOnlyMode":false}]}}"#;
        let OngoingTask::SnowflakeEtl(task) =
            OngoingTask::from_json_as(&OngoingTaskType::SnowflakeEtl, json).unwrap()
        else {
            panic!()
        };
        assert_eq!(task.task_type, OngoingTaskType::SnowflakeEtl);
        assert_eq!(task.task_id, 7);
        assert_eq!(task.connection_string_name.as_deref(), Some("snowflake-cs"));
        assert_eq!(task.connection_string.as_deref(), Some("account=acc;"));
        let configuration = task.configuration.unwrap();
        assert_eq!(configuration.snowflake_tables.len(), 1);
        assert_eq!(configuration.command_timeout, Some(30));
    }

    #[test]
    fn reads_a_cdc_sink_task() {
        let json = br#"{"TaskType":"CdcSink","TaskId":9,"TaskName":"orders","TaskState":"Enabled","ConnectionStringName":"pg","FactoryName":"Npgsql","Configuration":{"Name":"orders","ConnectionStringName":"pg","Tables":[]},"LastBatchTime":"2026-12-11T10:15:30.0000000Z","LastCheckpoint":"0/16B3748","SecondsSinceLastBatch":1.5,"LastActivityTime":null,"SecondsSinceLastActivity":null,"HealthIssue":"lagging"}"#;
        let OngoingTask::CdcSink(task) =
            OngoingTask::from_json_as(&OngoingTaskType::CdcSink, json).unwrap()
        else {
            panic!()
        };
        assert_eq!(task.factory_name.as_deref(), Some("Npgsql"));
        assert!(task.last_batch_time.is_some());
        assert_eq!(task.seconds_since_last_batch, Some(1.5));
        assert_eq!(task.health_issue.as_deref(), Some("lagging"));
        assert_eq!(task.last_checkpoint.as_deref(), Some("0/16B3748"));
    }
}
