//! Port of `Raven.Client/ServerWide/DatabaseRecord.cs` (with `DatabaseRecordWithEtag`,
//! `DatabaseLockMode`, `DatabaseStateStatus`, `DeletionInProgressStatus` and
//! `DocumentsCompressionConfiguration`) and `DatabaseTopology.cs` (with `LeaderStamp` and
//! `DatabasePromotionStatus`).
//!
//! Every field is present and serialized in C#'s order (nulls written), so a record
//! round-trips byte for byte. All are typed except `SchemaValidation` (RavenDB 7.2), a
//! `serde_json::Value` until schema validation is ported. `IndexHistoryEntry` is defined here, as in C#.
//! Not ported: the server-side logic (`AddIndex`, `DeleteIndex`, `GetDestinations`,
//! `WhoseTaskIsIt`, task-name helpers, `ReorderMembers`) and the internal sharding helpers
//! other than `Topologies`.

use crate::documents::attachments::RemoteAttachmentsConfiguration;
use crate::documents::indexes::analysis::AnalyzerDefinition;
use crate::documents::indexes::{
    AutoIndexDefinition, IndexDefinition, RollingIndex, RollingIndexDeployment,
};
use crate::documents::operations::ai::agents::AiAgentConfiguration;
use crate::documents::operations::ai::{
    AiConnectionString, EmbeddingsGenerationConfiguration, GenAiConfiguration,
};
use crate::documents::operations::backups::PeriodicBackupConfiguration;
use crate::documents::operations::cdc_sink::CdcSinkConfiguration;
use crate::documents::operations::configuration::{ClientConfiguration, StudioConfiguration};
use crate::documents::operations::data_archival::DataArchivalConfiguration;
use crate::documents::operations::etl::elastic_search::{
    ElasticSearchConnectionString, ElasticSearchEtlConfiguration,
};
use crate::documents::operations::etl::olap::{OlapConnectionString, OlapEtlConfiguration};
use crate::documents::operations::etl::queue::{QueueConnectionString, QueueEtlConfiguration};
use crate::documents::operations::etl::snowflake::{
    SnowflakeConnectionString, SnowflakeEtlConfiguration,
};
use crate::documents::operations::etl::sql::{SqlConnectionString, SqlEtlConfiguration};
use crate::documents::operations::etl::{RavenConnectionString, RavenEtlConfiguration};
use crate::documents::operations::expiration::ExpirationConfiguration;
use crate::documents::operations::queue_sink::QueueSinkConfiguration;
use crate::documents::operations::refresh::RefreshConfiguration;
use crate::documents::operations::replication::{
    ExternalReplication, PullReplicationAsSink, PullReplicationDefinition,
};
use crate::documents::operations::revisions::{
    RevisionsBinConfiguration, RevisionsCollectionConfiguration, RevisionsConfiguration,
};
use crate::documents::operations::time_series::TimeSeriesConfiguration;
use crate::documents::queries::sorting::SorterDefinition;
use crate::util::macros::server_enum;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

server_enum! {
    /// Port of `DatabaseLockMode`: whether the database can be deleted.
    pub enum DatabaseLockMode {
        /// `Unlock`: every change is applied.
        Unlock,
        /// `PreventDeletesIgnore`: deletion requests are ignored.
        PreventDeletesIgnore,
        /// `PreventDeletesError`: deletion requests fail.
        PreventDeletesError,
    }
}

server_enum! {
    /// Port of `DatabaseStateStatus`.
    pub enum DatabaseStateStatus {
        /// `Normal`.
        Normal,
        /// `RestoreInProgress`.
        RestoreInProgress,
    }
}

server_enum! {
    /// Port of `DeletionInProgressStatus`.
    pub enum DeletionInProgressStatus {
        /// `No`.
        No,
        /// `SoftDelete`: the data files stay on disk.
        SoftDelete,
        /// `HardDelete`: the data files are deleted.
        HardDelete,
    }
}

server_enum! {
    /// Port of `DatabasePromotionStatus`: why a promotable node isn't a member yet.
    pub enum DatabasePromotionStatus {
        /// `WaitingForFirstPromotion`.
        WaitingForFirstPromotion,
        /// `NotResponding`.
        NotResponding,
        /// `IndexNotUpToDate`.
        IndexNotUpToDate,
        /// `ChangeVectorNotMerged`.
        ChangeVectorNotMerged,
        /// `WaitingForResponse`.
        WaitingForResponse,
        /// `Ok`.
        Ok,
        /// `OutOfCpuCredits`.
        OutOfCpuCredits,
        /// `EarlyOutOfMemory`.
        EarlyOutOfMemory,
        /// `HighDirtyMemory`.
        HighDirtyMemory,
        /// `RaftIndexNotUpToDate`.
        RaftIndexNotUpToDate,
    }
}

/// The configuration of a database, stored in the cluster (C#'s `DatabaseRecord`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct DatabaseRecord {
    /// Port of `DatabaseName`.
    #[serde(default)]
    pub database_name: String,
    /// Port of `Disabled`.
    #[serde(default)]
    pub disabled: bool,
    /// Port of `Encrypted`.
    #[serde(default)]
    pub encrypted: bool,
    /// Port of `EtagForBackup`.
    #[serde(default)]
    pub etag_for_backup: i64,
    /// Port of `DeletionInProgress`: nodes (or `node$shard`) the database is being deleted
    /// from.
    #[serde(default)]
    pub deletion_in_progress: Option<HashMap<String, DeletionInProgressStatus>>,
    /// Port of `RollingIndexes`: the rolling deployments in progress, by index name.
    #[serde(default)]
    pub rolling_indexes: Option<HashMap<String, RollingIndex>>,
    /// Port of `DatabaseState`.
    #[serde(default)]
    pub database_state: DatabaseStateStatus,
    /// Port of `LockMode`.
    #[serde(default)]
    pub lock_mode: DatabaseLockMode,
    /// Port of `Topology`: the nodes of a non-sharded database.
    #[serde(default)]
    pub topology: Option<DatabaseTopology>,
    /// Port of `Sharding`: the shards of a sharded database.
    #[serde(default)]
    pub sharding: Option<crate::server_wide::sharding::ShardingConfiguration>,
    /// Port of `ConflictSolverConfig`: how replication conflicts are resolved.
    #[serde(default)]
    pub conflict_solver_config: Option<crate::server_wide::ConflictSolver>,
    /// Port of `SchemaValidation` (RavenDB 7.2): the JSON schemas the server checks
    /// collections against.
    #[serde(default)]
    pub schema_validation:
        Option<crate::documents::operations::schema_validation::SchemaValidationConfiguration>,
    /// Port of `DocumentsCompression`.
    #[serde(default)]
    pub documents_compression: Option<DocumentsCompressionConfiguration>,
    /// Port of `Sorters`: the database's custom sorters, by name.
    #[serde(default, deserialize_with = "null_as_default")]
    pub sorters: HashMap<String, SorterDefinition>,
    /// Port of `Analyzers`: the database's custom analyzers, by name.
    #[serde(default, deserialize_with = "null_as_default")]
    pub analyzers: HashMap<String, AnalyzerDefinition>,
    /// Port of `Indexes`: the static indexes, by name.
    #[serde(default)]
    pub indexes: Option<HashMap<String, IndexDefinition>>,
    /// Port of `IndexesHistory`: the previous definitions of each static index, newest
    /// first.
    #[serde(default)]
    pub indexes_history: Option<HashMap<String, Vec<IndexHistoryEntry>>>,
    /// Port of `AutoIndexes`: the auto indexes, by name.
    #[serde(default)]
    pub auto_indexes: Option<HashMap<String, AutoIndexDefinition>>,
    /// Port of `Settings`: database-level configuration overrides.
    #[serde(default, deserialize_with = "null_as_default")]
    pub settings: HashMap<String, String>,
    /// Port of `Revisions`.
    #[serde(default)]
    pub revisions: Option<RevisionsConfiguration>,
    /// Port of `RevisionsBin`.
    #[serde(default)]
    pub revisions_bin: Option<RevisionsBinConfiguration>,
    /// Port of `TimeSeries`.
    #[serde(default)]
    pub time_series: Option<TimeSeriesConfiguration>,
    /// Port of `RevisionsForConflicts`.
    #[serde(default)]
    pub revisions_for_conflicts: Option<RevisionsCollectionConfiguration>,
    /// Port of `Expiration`.
    #[serde(default)]
    pub expiration: Option<ExpirationConfiguration>,
    /// Port of `Refresh`.
    #[serde(default)]
    pub refresh: Option<RefreshConfiguration>,
    /// Port of `DataArchival`.
    #[serde(default)]
    pub data_archival: Option<DataArchivalConfiguration>,
    /// Port of `RemoteAttachments` (7.2): where attachment content is uploaded.
    #[serde(default)]
    pub remote_attachments: Option<RemoteAttachmentsConfiguration>,
    /// Port of `Integrations`.
    #[serde(default)]
    pub integrations:
        Option<crate::server_wide::operations::integrations::IntegrationConfigurations>,
    /// Port of `PeriodicBackups`.
    #[serde(default, deserialize_with = "null_as_default")]
    pub periodic_backups: Vec<PeriodicBackupConfiguration>,
    /// Port of `ExternalReplications`.
    #[serde(default, deserialize_with = "null_as_default")]
    pub external_replications: Vec<ExternalReplication>,
    /// Port of `SinkPullReplications`.
    #[serde(default, deserialize_with = "null_as_default")]
    pub sink_pull_replications: Vec<PullReplicationAsSink>,
    /// Port of `HubPullReplications`.
    #[serde(default, deserialize_with = "null_as_default")]
    pub hub_pull_replications: Vec<PullReplicationDefinition>,
    /// Port of `RavenConnectionStrings`, by name.
    #[serde(default, deserialize_with = "null_as_default")]
    pub raven_connection_strings: HashMap<String, RavenConnectionString>,
    /// Port of `SqlConnectionStrings`, by name.
    #[serde(default, deserialize_with = "null_as_default")]
    pub sql_connection_strings: HashMap<String, SqlConnectionString>,
    /// Port of `OlapConnectionStrings`, by name.
    #[serde(default, deserialize_with = "null_as_default")]
    pub olap_connection_strings: HashMap<String, OlapConnectionString>,
    /// Port of `ElasticSearchConnectionStrings`, by name.
    #[serde(default, deserialize_with = "null_as_default")]
    pub elastic_search_connection_strings: HashMap<String, ElasticSearchConnectionString>,
    /// Port of `QueueConnectionStrings`, by name.
    #[serde(default, deserialize_with = "null_as_default")]
    pub queue_connection_strings: HashMap<String, QueueConnectionString>,
    /// Port of `SnowflakeConnectionStrings`, by name.
    #[serde(default, deserialize_with = "null_as_default")]
    pub snowflake_connection_strings: HashMap<String, SnowflakeConnectionString>,
    /// Port of `AiConnectionStrings`, by name.
    #[serde(default, deserialize_with = "null_as_default")]
    pub ai_connection_strings: HashMap<String, AiConnectionString>,
    /// Port of `AiAgents`.
    #[serde(default, deserialize_with = "null_as_default")]
    pub ai_agents: Vec<AiAgentConfiguration>,
    /// Port of `RavenEtls`.
    #[serde(default, deserialize_with = "null_as_default")]
    pub raven_etls: Vec<RavenEtlConfiguration>,
    /// Port of `SqlEtls`.
    #[serde(default, deserialize_with = "null_as_default")]
    pub sql_etls: Vec<SqlEtlConfiguration>,
    /// Port of `ElasticSearchEtls`.
    #[serde(default, deserialize_with = "null_as_default")]
    pub elastic_search_etls: Vec<ElasticSearchEtlConfiguration>,
    /// Port of `OlapEtls`.
    #[serde(default, deserialize_with = "null_as_default")]
    pub olap_etls: Vec<OlapEtlConfiguration>,
    /// Port of `QueueEtls`.
    #[serde(default, deserialize_with = "null_as_default")]
    pub queue_etls: Vec<QueueEtlConfiguration>,
    /// Port of `QueueSinks`.
    #[serde(default, deserialize_with = "null_as_default")]
    pub queue_sinks: Vec<QueueSinkConfiguration>,
    /// Port of `CdcSinks`.
    #[serde(default, deserialize_with = "null_as_default")]
    pub cdc_sinks: Vec<CdcSinkConfiguration>,
    /// Port of `SnowflakeEtls`.
    #[serde(default, deserialize_with = "null_as_default")]
    pub snowflake_etls: Vec<SnowflakeEtlConfiguration>,
    /// Port of `EmbeddingsGenerations`.
    #[serde(default, deserialize_with = "null_as_default")]
    pub embeddings_generations: Vec<EmbeddingsGenerationConfiguration>,
    /// Port of `GenAis`.
    #[serde(default, deserialize_with = "null_as_default")]
    pub gen_ais: Vec<GenAiConfiguration>,
    /// Port of `Client`: the client configuration of the database, which overrides the
    /// server-wide one.
    #[serde(default)]
    pub client: Option<ClientConfiguration>,
    /// Port of `Studio`: the Studio settings of the database.
    #[serde(default)]
    pub studio: Option<StudioConfiguration>,
    /// Port of `TruncatedClusterTransactionCommandsCount`.
    #[serde(default)]
    pub truncated_cluster_transaction_commands_count: i64,
    /// Port of `UnusedDatabaseIds`.
    #[serde(default, deserialize_with = "null_as_default")]
    pub unused_database_ids: HashSet<String>,
    /// Port of the internal `SupportedFeatures`, written by the server.
    #[serde(default)]
    supported_features: Option<Vec<String>>,
}

impl Default for DatabaseRecord {
    fn default() -> Self {
        Self {
            database_name: String::new(),
            disabled: false,
            encrypted: false,
            etag_for_backup: 0,
            deletion_in_progress: None,
            rolling_indexes: None,
            database_state: DatabaseStateStatus::Normal,
            lock_mode: DatabaseLockMode::Unlock,
            topology: None,
            sharding: None,
            conflict_solver_config: None,
            schema_validation: None,
            documents_compression: None,
            sorters: HashMap::new(),
            analyzers: HashMap::new(),
            indexes: None,
            indexes_history: None,
            auto_indexes: None,
            settings: HashMap::new(),
            revisions: None,
            revisions_bin: None,
            time_series: None,
            revisions_for_conflicts: None,
            expiration: None,
            refresh: None,
            data_archival: None,
            remote_attachments: None,
            integrations: None,
            periodic_backups: Vec::new(),
            external_replications: Vec::new(),
            sink_pull_replications: Vec::new(),
            hub_pull_replications: Vec::new(),
            raven_connection_strings: HashMap::new(),
            sql_connection_strings: HashMap::new(),
            olap_connection_strings: HashMap::new(),
            elastic_search_connection_strings: HashMap::new(),
            queue_connection_strings: HashMap::new(),
            snowflake_connection_strings: HashMap::new(),
            ai_connection_strings: HashMap::new(),
            ai_agents: Vec::new(),
            raven_etls: Vec::new(),
            sql_etls: Vec::new(),
            elastic_search_etls: Vec::new(),
            olap_etls: Vec::new(),
            queue_etls: Vec::new(),
            queue_sinks: Vec::new(),
            cdc_sinks: Vec::new(),
            snowflake_etls: Vec::new(),
            embeddings_generations: Vec::new(),
            gen_ais: Vec::new(),
            client: None,
            studio: None,
            truncated_cluster_transaction_commands_count: 0,
            unused_database_ids: HashSet::new(),
            supported_features: None,
        }
    }
}

impl DatabaseRecord {
    /// Port of `DatabaseRecord(string databaseName)`: the name is trimmed.
    pub fn new(database_name: impl AsRef<str>) -> Self {
        Self {
            database_name: database_name.as_ref().trim().to_owned(),
            ..Self::default()
        }
    }

    /// Port of `IsSharded`: whether the record defines shards.
    pub fn is_sharded(&self) -> bool {
        self.sharding
            .as_ref()
            .and_then(|sharding| sharding.shards.as_ref())
            .is_some_and(|shards| !shards.is_empty())
    }

    /// Port of `GetIndexesCount`: static and auto indexes.
    pub fn indexes_count(&self) -> usize {
        self.indexes.as_ref().map_or(0, HashMap::len)
            + self.auto_indexes.as_ref().map_or(0, HashMap::len)
    }

    /// Port of `ValidateTopologyNodes`: whether the record places the database on at least
    /// one node (or every shard on one).
    pub fn validate_topology_nodes(&self) -> bool {
        if self.topology.as_ref().is_some_and(|t| t.count() > 0) {
            return true;
        }
        self.sharding
            .as_ref()
            .and_then(|sharding| sharding.shards.as_ref())
            .is_some_and(|shards| shards.values().all(|shard| shard.count() > 0))
    }

    /// Port of the internal `Topologies`: the topology of a regular database (named after
    /// it), or of every shard (named `database$shard`).
    pub fn topologies(&self) -> Vec<(String, &DatabaseTopology)> {
        if let Some(shards) = self
            .sharding
            .as_ref()
            .and_then(|sharding| sharding.shards.as_ref())
            .filter(|shards| !shards.is_empty())
        {
            return shards
                .iter()
                .map(|(number, topology)| (format!("{}${number}", self.database_name), topology))
                .collect();
        }
        self.topology
            .iter()
            .map(|topology| (self.database_name.clone(), topology))
            .collect()
    }

    /// Port of `SupportedFeatures`: the features the server reports for the database.
    pub fn supported_features(&self) -> &[String] {
        self.supported_features.as_deref().unwrap_or_default()
    }
}

/// Port of `IndexHistoryEntry`: a previous definition of a static index, from
/// [`DatabaseRecord::indexes_history`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct IndexHistoryEntry {
    /// Port of `Definition`.
    #[serde(default)]
    pub definition: Option<IndexDefinition>,
    /// Port of `Source`: who put the definition (a client address, Studio, …).
    #[serde(default)]
    pub source: Option<String>,
    /// Port of `CreatedAt`.
    #[serde(with = "crate::serde::date_time")]
    pub created_at: DateTime<Utc>,
    /// Port of `RollingDeployment`: the state of its rolling deployment on each node.
    #[serde(default)]
    pub rolling_deployment: Option<HashMap<String, RollingIndexDeployment>>,
}

/// Port of `DatabaseRecordWithEtag`: a record read from the cluster, with its etag.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct DatabaseRecordWithEtag {
    /// The record.
    #[serde(flatten)]
    pub record: DatabaseRecord,
    /// Port of `Etag`: the Raft index of the record's last change.
    #[serde(default)]
    pub etag: i64,
}

impl std::ops::Deref for DatabaseRecordWithEtag {
    type Target = DatabaseRecord;

    fn deref(&self) -> &DatabaseRecord {
        &self.record
    }
}

/// Port of `DocumentsCompressionConfiguration`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct DocumentsCompressionConfiguration {
    /// Port of `Collections`: the collections to compress.
    #[serde(default, deserialize_with = "null_as_default")]
    pub collections: Vec<String>,
    /// Port of `CompressAllCollections`: compress every collection (then `collections` is
    /// ignored).
    #[serde(default)]
    pub compress_all_collections: bool,
    /// Port of `CompressRevisions`.
    #[serde(default)]
    pub compress_revisions: bool,
}

impl DocumentsCompressionConfiguration {
    /// Port of `DocumentsCompressionConfiguration(compressRevisions, collections)`.
    pub fn new<I, S>(compress_revisions: bool, collections: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            collections: collections.into_iter().map(Into::into).collect(),
            compress_all_collections: false,
            compress_revisions,
        }
    }

    /// Port of `DocumentsCompressionConfiguration(compressRevisions, compressAllCollections,
    /// collections)`.
    pub fn with_all_collections<I, S>(
        compress_revisions: bool,
        compress_all_collections: bool,
        collections: I,
    ) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            compress_all_collections,
            ..Self::new(compress_revisions, collections)
        }
    }
}

/// C#'s `Equals`: collections compare as case-insensitive sets.
impl PartialEq for DocumentsCompressionConfiguration {
    fn eq(&self, other: &Self) -> bool {
        let set = |collections: &[String]| -> HashSet<String> {
            collections.iter().map(|c| c.to_lowercase()).collect()
        };
        self.compress_revisions == other.compress_revisions
            && self.compress_all_collections == other.compress_all_collections
            && set(&self.collections) == set(&other.collections)
    }
}

impl Eq for DocumentsCompressionConfiguration {}

/// Port of `LeaderStamp`: the Raft term and index of the last topology change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct LeaderStamp {
    /// Port of `Index`.
    #[serde(default = "minus_one")]
    pub index: i64,
    /// Port of `Term`.
    #[serde(default = "minus_one")]
    pub term: i64,
    /// Port of `LeadersTicks`.
    #[serde(default = "minus_one")]
    pub leaders_ticks: i64,
}

impl Default for LeaderStamp {
    fn default() -> Self {
        Self {
            index: -1,
            term: -1,
            leaders_ticks: -1,
        }
    }
}

fn minus_one() -> i64 {
    -1
}

fn one() -> i32 {
    1
}

/// Port of `DatabaseTopology`: the nodes of a database group and their roles.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct DatabaseTopology {
    /// Port of `Members`: nodes that serve the database.
    #[serde(default, deserialize_with = "null_as_default")]
    pub members: Vec<String>,
    /// Port of `Promotables`: nodes catching up.
    #[serde(default, deserialize_with = "null_as_default")]
    pub promotables: Vec<String>,
    /// Port of `Rehabs`: nodes recovering from a failure.
    #[serde(default, deserialize_with = "null_as_default")]
    pub rehabs: Vec<String>,
    /// Port of `PredefinedMentors`: the mentor of each promotable node.
    #[serde(default, deserialize_with = "null_as_default")]
    pub predefined_mentors: HashMap<String, String>,
    /// Port of `DemotionReasons`.
    #[serde(default, deserialize_with = "null_as_default")]
    pub demotion_reasons: HashMap<String, String>,
    /// Port of `PromotablesStatus`.
    #[serde(default, deserialize_with = "null_as_default")]
    pub promotables_status: HashMap<String, DatabasePromotionStatus>,
    /// Port of `Stamp`.
    #[serde(default)]
    pub stamp: Option<LeaderStamp>,
    /// Port of `DynamicNodesDistribution`: whether the cluster moves the database when nodes
    /// fail.
    #[serde(default)]
    pub dynamic_nodes_distribution: bool,
    /// Port of `ReplicationFactor` (1 by default).
    #[serde(default = "one")]
    pub replication_factor: i32,
    /// Port of `PriorityOrder`: the order clients prefer the members in.
    #[serde(default)]
    pub priority_order: Option<Vec<String>>,
    /// Port of `NodesModifiedAt`.
    #[serde(default, with = "crate::serde::date_time::option")]
    pub nodes_modified_at: Option<DateTime<Utc>>,
    /// Port of `DatabaseTopologyIdBase64`.
    #[serde(default)]
    pub database_topology_id_base64: Option<String>,
    /// Port of `ClusterTransactionIdBase64`.
    #[serde(default)]
    pub cluster_transaction_id_base64: Option<String>,
}

impl Default for DatabaseTopology {
    fn default() -> Self {
        Self {
            members: Vec::new(),
            promotables: Vec::new(),
            rehabs: Vec::new(),
            predefined_mentors: HashMap::new(),
            demotion_reasons: HashMap::new(),
            promotables_status: HashMap::new(),
            stamp: None,
            dynamic_nodes_distribution: false,
            replication_factor: 1,
            priority_order: None,
            nodes_modified_at: None,
            database_topology_id_base64: None,
            cluster_transaction_id_base64: None,
        }
    }
}

impl DatabaseTopology {
    /// An empty topology (replication factor 1).
    pub fn new() -> Self {
        Self::default()
    }

    /// Port of `AllNodes`: members, promotables and rehabs.
    pub fn all_nodes(&self) -> impl Iterator<Item = &str> {
        self.members
            .iter()
            .chain(&self.promotables)
            .chain(&self.rehabs)
            .map(String::as_str)
    }

    /// Port of `Count`: the number of members, promotables and rehabs.
    pub fn count(&self) -> usize {
        self.members.len() + self.promotables.len() + self.rehabs.len()
    }

    /// Port of `RelevantFor`: whether `node_tag` holds the database.
    pub fn relevant_for(&self, node_tag: &str) -> bool {
        self.all_nodes().any(|node| node == node_tag)
    }

    /// Port of `RemoveFromTopology`: removes `node_tag` from every role and map.
    pub fn remove_from_topology(&mut self, node_tag: &str) {
        self.members.retain(|m| m != node_tag);
        self.promotables.retain(|p| p != node_tag);
        self.rehabs.retain(|r| r != node_tag);
        self.demotion_reasons.remove(node_tag);
        self.promotables_status.remove(node_tag);
        self.predefined_mentors.remove(node_tag);
        if let Some(priority_order) = &mut self.priority_order {
            priority_order.retain(|p| p != node_tag);
        }
    }
}

fn null_as_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    crate::http::server_node::null_as_default(deserializer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    const DEFAULT: &str =
        include_str!("../../tests/fixtures/commands/database_record_default.json");
    const FULL: &str = include_str!("../../tests/fixtures/commands/database_record_full.json");

    #[test]
    fn writes_the_default_record_like_csharp() {
        let record = DatabaseRecord::new("  db ");
        assert_eq!(serde_json::to_string(&record).unwrap(), DEFAULT);
        let read: DatabaseRecord = serde_json::from_str(DEFAULT).unwrap();
        assert_eq!(read, record);
    }

    #[test]
    fn writes_a_configured_record_like_csharp() {
        let mut record = DatabaseRecord::new("db");
        record.disabled = true;
        record.encrypted = true;
        record.lock_mode = DatabaseLockMode::PreventDeletesError;
        record.topology = Some(DatabaseTopology {
            members: vec!["A".into()],
            ..DatabaseTopology::new()
        });
        record.documents_compression =
            Some(DocumentsCompressionConfiguration::new(true, ["Users"]));
        record.settings.insert("x".into(), "y".into());
        assert_eq!(serde_json::to_string(&record).unwrap(), FULL);
        assert_eq!(
            serde_json::from_str::<DatabaseRecord>(FULL).unwrap(),
            record
        );
    }

    #[test]
    fn reads_a_record_from_the_server() {
        let read: DatabaseRecordWithEtag = serde_json::from_str(include_str!(
            "../../tests/fixtures/commands/responses/database_record.json"
        ))
        .unwrap();
        assert_eq!(read.etag, 3);
        assert_eq!(read.database_name, "fixtures");
        assert_eq!(read.indexes_count(), 0);
        assert!(!read.is_sharded());
        assert!(read.validate_topology_nodes());
        assert_eq!(read.supported_features().len(), 2);
        let topology = read.topology.as_ref().unwrap();
        assert_eq!(
            topology.stamp,
            Some(LeaderStamp {
                index: 3,
                term: 1,
                leaders_ticks: -2
            })
        );
        assert!(topology.relevant_for("A"));
        assert!(!topology.relevant_for("B"));
        assert!(topology.nodes_modified_at.is_some());
    }

    /// A record with a task of each ongoing-task type, captured from a 6.2.24 server.
    #[test]
    fn reads_the_ongoing_tasks_of_a_record_from_the_server() {
        let cases: serde_json::Map<String, Value> = serde_json::from_str(include_str!(
            "../../tests/fixtures/ongoing_tasks/responses/ongoing_tasks.json"
        ))
        .unwrap();
        let json = cases["database_record"].as_str().unwrap();
        let read: DatabaseRecordWithEtag = serde_json::from_str(json).unwrap();
        assert_eq!(read.periodic_backups.len(), 1);
        assert_eq!(read.periodic_backups[0].name.as_deref(), Some("backup"));
        assert_eq!(read.external_replications.len(), 1);
        assert_eq!(
            read.external_replications[0].database.as_deref(),
            Some("dst")
        );
        assert_eq!(read.sink_pull_replications.len(), 1);
        assert_eq!(read.hub_pull_replications.len(), 1);
        assert_eq!(read.raven_etls.len(), 1);
        assert_eq!(read.sql_etls.len(), 1);
        assert_eq!(read.olap_etls.len(), 1);
        assert_eq!(read.elastic_search_etls.len(), 1);
        assert_eq!(read.queue_etls.len(), 1);
        assert_eq!(read.queue_sinks.len(), 1);
        for (name, present) in [
            ("raven", read.raven_connection_strings.contains_key("raven")),
            ("sql", read.sql_connection_strings.contains_key("sql")),
            ("olap", read.olap_connection_strings.contains_key("olap")),
            (
                "elastic",
                read.elastic_search_connection_strings
                    .contains_key("elastic"),
            ),
            ("kafka", read.queue_connection_strings.contains_key("kafka")),
        ] {
            assert!(present, "connection string {name}");
        }
        // The SQL connection string's password stays out of Debug output.
        assert!(!format!("{read:?}").contains("user=root"));
        // What the client writes reads back the same.
        let written = serde_json::to_string(&read.record).unwrap();
        assert_eq!(
            serde_json::from_str::<DatabaseRecord>(&written).unwrap(),
            read.record
        );
    }

    #[test]
    fn round_trips_the_csharp_record_with_indexes() {
        let others: Value =
            serde_json::from_str(include_str!("../../tests/fixtures/indexes/others.json")).unwrap();
        let json = others["database_record"].as_str().unwrap();
        let record: DatabaseRecord = serde_json::from_str(json).unwrap();
        assert_eq!(record.indexes_count(), 2);
        let index = &record.indexes.as_ref().unwrap()["Users/ByName"];
        assert_eq!(
            index.priority,
            Some(crate::documents::indexes::IndexPriority::Normal)
        );
        let history = &record.indexes_history.as_ref().unwrap()["Users/ByName"][0];
        assert_eq!(history.source.as_deref(), Some("127.0.0.1"));
        assert_eq!(
            record.rolling_indexes.as_ref().unwrap()["Users/ByName"].raft_command_index,
            9
        );
        assert_eq!(
            record.analyzers["MyAnalyzer"].name.as_deref(),
            Some("MyAnalyzer")
        );
        // One entry per map, so the output order is C#'s.
        assert_eq!(serde_json::to_string(&record).unwrap(), json);
    }

    #[test]
    fn reads_a_record_with_indexes_from_the_server() {
        let read: DatabaseRecordWithEtag = serde_json::from_str(include_str!(
            "../../tests/fixtures/indexes/responses/database_record_with_indexes.json"
        ))
        .unwrap();
        let indexes = read.indexes.as_ref().unwrap();
        assert!(indexes.contains_key("Users/ByName"));
        assert!(!read.auto_indexes.as_ref().unwrap().is_empty());
        let history = read.indexes_history.as_ref().unwrap();
        assert!(history.values().flatten().any(|entry| {
            entry
                .rolling_deployment
                .as_ref()
                .is_some_and(|d| !d.is_empty())
        }));
        assert!(indexes.values().all(|index| index.index_type().is_ok()));
    }

    #[test]
    fn reads_a_record_with_vector_indexes_from_the_server() {
        use crate::documents::indexes::vector::VectorEmbeddingType;
        let read: DatabaseRecordWithEtag = serde_json::from_str(include_str!(
            "../../tests/fixtures/indexes/responses/database_record_with_vector_indexes.json"
        ))
        .unwrap();
        let indexes = read.indexes.as_ref().unwrap();
        let vector = indexes["Dtos/ByVector"].fields["Embedding"]
            .vector
            .as_ref()
            .unwrap();
        assert_eq!(vector.number_of_edges, Some(10));
        assert!(
            indexes["Users/SchemaErrors"]
                .schema_definitions
                .as_ref()
                .is_some_and(|s| s.contains_key("Users"))
        );
        let auto = &read.auto_indexes.as_ref().unwrap()["Auto/Dtos/ByVector.search(Embedding)"];
        let field = &auto.map_fields["vector.search(Embedding)"];
        let vector = field.vector.as_ref().unwrap();
        assert_eq!(vector.source_field_name.as_deref(), Some("Embedding"));
        assert_eq!(
            vector.options.source_embedding_type,
            VectorEmbeddingType::Single
        );
    }

    #[test]
    fn topology_helpers() {
        let mut topology: DatabaseTopology = serde_json::from_str(
            r#"{"Members":["A","B"],"Promotables":["C"],"Rehabs":null,"PromotablesStatus":{"C":"IndexNotUpToDate","D":"Later"},"PriorityOrder":["B","A"]}"#,
        )
        .unwrap();
        assert_eq!(topology.replication_factor, 1);
        assert_eq!(topology.count(), 3);
        assert_eq!(
            topology.promotables_status["D"],
            DatabasePromotionStatus::Unknown("Later".into())
        );
        topology.remove_from_topology("B");
        topology.remove_from_topology("C");
        assert_eq!(topology.all_nodes().collect::<Vec<_>>(), ["A"]);
        assert_eq!(
            topology.priority_order.as_deref(),
            Some(&["A".to_owned()][..])
        );
        assert!(topology.promotables_status.contains_key("D"));
    }

    #[test]
    fn compression_compares_collections_case_insensitively() {
        assert_eq!(
            DocumentsCompressionConfiguration::new(false, ["Users", "orders"]),
            DocumentsCompressionConfiguration::new(false, ["Orders", "users"])
        );
        assert_ne!(
            DocumentsCompressionConfiguration::new(false, ["Users"]),
            DocumentsCompressionConfiguration::with_all_collections(false, true, ["Users"])
        );
    }
}
