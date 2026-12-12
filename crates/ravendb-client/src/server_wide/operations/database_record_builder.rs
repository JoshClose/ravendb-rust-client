//! Port of `Raven.Client/ServerWide/Operations/DatabaseRecordBuilder.cs`.
//!
//! C#'s nested builders for ETL, backups, replication, connection strings and integrations
//! (`WithEtls(b => b.AddRavenEtl(…))`, …) become methods of [`DatabaseRecordBuilder`]
//! itself (`add_raven_etl`, …); the topology builders stay closures.

use crate::documents::indexes::IndexDefinition;
use crate::documents::indexes::analysis::AnalyzerDefinition;
use crate::documents::operations::ai::{AiConnectionString, EmbeddingsGenerationConfiguration};
use crate::documents::operations::backups::PeriodicBackupConfiguration;
use crate::documents::operations::configuration::{ClientConfiguration, StudioConfiguration};
use crate::documents::operations::connection_strings::ConnectionString;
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
use crate::documents::operations::refresh::RefreshConfiguration;
use crate::documents::operations::replication::{
    ExternalReplication, PullReplicationAsSink, PullReplicationDefinition,
};
use crate::documents::operations::revisions::{RevisionsBinConfiguration, RevisionsConfiguration};
use crate::documents::operations::time_series::TimeSeriesConfiguration;
use crate::documents::queries::sorting::SorterDefinition;
use crate::exceptions::{Error, Result};
use crate::server_wide::operations::integrations::IntegrationConfigurations;
use crate::server_wide::operations::integrations::postgresql::PostgreSqlConfiguration;
use crate::server_wide::sharding::{
    OrchestratorConfiguration, OrchestratorTopology, ShardingConfiguration,
};
use crate::server_wide::{
    DatabaseLockMode, DatabaseRecord, DatabaseTopology, DocumentsCompressionConfiguration,
};
use crate::util::ResourceNameValidator;
use std::collections::HashMap;

/// Builds a [`DatabaseRecord`] (C#'s `DatabaseRecordBuilder`); pass it to
/// [`CreateDatabaseOperation::new`](super::CreateDatabaseOperation::new).
///
/// ```
/// use ravendb_client::server_wide::operations::{CreateDatabaseOperation, DatabaseRecordBuilder};
///
/// let operation = CreateDatabaseOperation::new(
///     DatabaseRecordBuilder::regular("Northwind")?
///         .with_topology(|t| t.add_node("A")?.add_node("B")?.enable_dynamic_nodes_distribution())?
///         .with_settings([("Indexing.MapBatchSize", "128")]),
/// )?;
/// # Ok::<(), ravendb_client::Error>(())
/// ```
#[derive(Debug, Clone)]
#[must_use]
pub struct DatabaseRecordBuilder {
    record: DatabaseRecord,
}

impl DatabaseRecordBuilder {
    /// Port of `Regular(databaseName)`: a non-sharded database. Fails if the name isn't a
    /// valid database name.
    pub fn regular(database_name: impl Into<String>) -> Result<Self> {
        let database_name = database_name.into();
        ResourceNameValidator::assert_valid_database_name(&database_name)?;
        let mut record = DatabaseRecord::default();
        record.database_name = database_name;
        Ok(Self { record })
    }

    /// Port of `Sharded(databaseName, builder)`: a sharded database, with its shards and
    /// orchestrators. Fails if the name isn't valid or no shard was added.
    ///
    /// ```
    /// use ravendb_client::server_wide::operations::DatabaseRecordBuilder;
    ///
    /// let record = DatabaseRecordBuilder::sharded("Orders", |s| {
    ///     s.orchestrator(|o| o.add_node("A"))?
    ///         .add_shard(0, |t| t.add_node("A"))?
    ///         .add_shard(1, |t| t.add_node("A"))
    /// })?
    /// .to_database_record();
    /// assert!(record.is_sharded());
    /// # Ok::<(), ravendb_client::Error>(())
    /// ```
    pub fn sharded(
        database_name: impl Into<String>,
        configure: impl FnOnce(
            ShardedTopologyConfigurationBuilder,
        ) -> Result<ShardedTopologyConfigurationBuilder>,
    ) -> Result<Self> {
        let mut builder = Self::regular(database_name)?;
        let configured = configure(ShardedTopologyConfigurationBuilder {
            sharding: ShardingConfiguration::new(),
        })?;
        if configured
            .sharding
            .shards
            .as_ref()
            .is_none_or(|shards| shards.is_empty())
        {
            return Err(Error::invalid_operation(
                "At least one shard is required. Use 'AddShard' to add a shard to the topology.",
            ));
        }
        builder.record.sharding = Some(configured.sharding);
        Ok(builder)
    }

    /// Port of `WithTopology(DatabaseTopology)`.
    pub fn topology(mut self, topology: DatabaseTopology) -> Self {
        self.record.topology = Some(topology);
        self
    }

    /// Port of `WithTopology(Action<ITopologyConfigurationBuilder>)`: adds nodes to the
    /// topology.
    pub fn with_topology(
        mut self,
        configure: impl FnOnce(TopologyConfigurationBuilder) -> Result<TopologyConfigurationBuilder>,
    ) -> Result<Self> {
        let topology = self.record.topology.take();
        let configured = configure(TopologyConfigurationBuilder { topology })?;
        self.record.topology = configured.topology;
        Ok(self)
    }

    /// Port of `WithReplicationFactor`.
    pub fn with_replication_factor(mut self, replication_factor: i32) -> Self {
        self.record
            .topology
            .get_or_insert_with(DatabaseTopology::new)
            .replication_factor = replication_factor;
        self
    }

    /// Port of `Disabled`.
    pub fn disabled(mut self) -> Self {
        self.record.disabled = true;
        self
    }

    /// Port of `Encrypted`.
    pub fn encrypted(mut self) -> Self {
        self.record.encrypted = true;
        self
    }

    /// Port of `WithLockMode`.
    pub fn with_lock_mode(mut self, lock_mode: DatabaseLockMode) -> Self {
        self.record.lock_mode = lock_mode;
        self
    }

    /// Port of `ConfigureDocumentsCompression`.
    pub fn configure_documents_compression(
        mut self,
        configuration: DocumentsCompressionConfiguration,
    ) -> Self {
        self.record.documents_compression = Some(configuration);
        self
    }

    /// Port of `WithSorters`: adds custom sorters. Fails if one has no name or a sorter of
    /// that name was already added (C#'s `Dictionary.Add`).
    pub fn with_sorters(
        mut self,
        sorters: impl IntoIterator<Item = SorterDefinition>,
    ) -> Result<Self> {
        for sorter in sorters {
            let name = sorter.name.clone();
            add_by_name(&mut self.record.sorters, name.as_deref(), sorter)?;
        }
        Ok(self)
    }

    /// Port of `WithAnalyzers`: adds custom analyzers. Fails if one has no name or an
    /// analyzer of that name was already added.
    pub fn with_analyzers(
        mut self,
        analyzers: impl IntoIterator<Item = AnalyzerDefinition>,
    ) -> Result<Self> {
        for analyzer in analyzers {
            let name = analyzer.name.clone();
            add_by_name(&mut self.record.analyzers, name.as_deref(), analyzer)?;
        }
        Ok(self)
    }

    /// Port of `WithIndexes`: adds static indexes, created with the database. Fails if an
    /// index of the same name was already added.
    pub fn with_indexes(
        mut self,
        indexes: impl IntoIterator<Item = IndexDefinition>,
    ) -> Result<Self> {
        let mut indexes = indexes.into_iter().peekable();
        if indexes.peek().is_none() {
            return Ok(self);
        }
        let record_indexes = self.record.indexes.get_or_insert_with(HashMap::new);
        for index in indexes {
            let name = index.name.clone();
            add_by_name(record_indexes, Some(&name), index)?;
        }
        Ok(self)
    }

    /// Port of `WithIntegrations(builder => builder.ConfigurePostgreSql(configuration))`: the
    /// PostgreSQL protocol configuration.
    pub fn with_postgresql(mut self, configuration: PostgreSqlConfiguration) -> Self {
        self.record
            .integrations
            .get_or_insert_with(IntegrationConfigurations::default)
            .postgre_sql = Some(configuration);
        self
    }

    /// Port of `WithSettings`: replaces the database settings.
    pub fn with_settings<I, K, V>(mut self, settings: I) -> Self
    where
        I: IntoIterator<Item = (K, V)>,
        K: Into<String>,
        V: Into<String>,
    {
        self.record.settings = settings
            .into_iter()
            .map(|(k, v)| (k.into(), v.into()))
            .collect::<HashMap<_, _>>();
        self
    }

    /// Port of `ConfigureRevisions`.
    pub fn configure_revisions(mut self, configuration: RevisionsConfiguration) -> Self {
        self.record.revisions = Some(configuration);
        self
    }

    /// Port of `ConfigureRevisionsBin`.
    pub fn configure_revisions_bin(mut self, configuration: RevisionsBinConfiguration) -> Self {
        self.record.revisions_bin = Some(configuration);
        self
    }

    /// Port of `WithEtls(builder => builder.AddRavenEtl(configuration))`.
    pub fn add_raven_etl(mut self, configuration: RavenEtlConfiguration) -> Self {
        self.record.raven_etls.push(configuration);
        self
    }

    /// Port of `WithEtls(builder => builder.AddSqlEtl(configuration))`.
    pub fn add_sql_etl(mut self, configuration: SqlEtlConfiguration) -> Self {
        self.record.sql_etls.push(configuration);
        self
    }

    /// Port of `WithEtls(builder => builder.AddElasticSearchEtl(configuration))`.
    pub fn add_elastic_search_etl(mut self, configuration: ElasticSearchEtlConfiguration) -> Self {
        self.record.elastic_search_etls.push(configuration);
        self
    }

    /// Port of `WithEtls(builder => builder.AddOlapEtl(configuration))`.
    pub fn add_olap_etl(mut self, configuration: OlapEtlConfiguration) -> Self {
        self.record.olap_etls.push(configuration);
        self
    }

    /// Port of `WithEtls(builder => builder.AddQueueEtl(configuration))`.
    pub fn add_queue_etl(mut self, configuration: QueueEtlConfiguration) -> Self {
        self.record.queue_etls.push(configuration);
        self
    }

    /// Port of `WithEtls(builder => builder.AddSnowflakeEtl(configuration))` (RavenDB 7.2).
    pub fn add_snowflake_etl(mut self, configuration: SnowflakeEtlConfiguration) -> Self {
        self.record.snowflake_etls.push(configuration);
        self
    }

    /// Port of `WithEtls(builder => builder.AddEmbeddingsGeneration(configuration))` (RavenDB
    /// 7.2).
    pub fn add_embeddings_generation(
        mut self,
        configuration: EmbeddingsGenerationConfiguration,
    ) -> Self {
        self.record.embeddings_generations.push(configuration);
        self
    }

    /// Port of `WithBackups(builder => builder.AddPeriodicBackup(configuration))`.
    pub fn add_periodic_backup(mut self, configuration: PeriodicBackupConfiguration) -> Self {
        self.record.periodic_backups.push(configuration);
        self
    }

    /// Port of `WithReplication(builder => builder.AddExternalReplication(configuration))`.
    pub fn add_external_replication(mut self, configuration: ExternalReplication) -> Self {
        self.record.external_replications.push(configuration);
        self
    }

    /// Port of `WithReplication(builder => builder.AddPullReplicationSink(configuration))`.
    pub fn add_pull_replication_sink(mut self, configuration: PullReplicationAsSink) -> Self {
        self.record.sink_pull_replications.push(configuration);
        self
    }

    /// Port of `WithReplication(builder => builder.AddPullReplicationHub(configuration))`.
    pub fn add_pull_replication_hub(mut self, configuration: PullReplicationDefinition) -> Self {
        self.record.hub_pull_replications.push(configuration);
        self
    }

    /// Port of `WithConnectionStrings(builder => builder.AddRavenConnectionString(…))`. Fails
    /// if the connection string has no name or one of that name was already added.
    pub fn add_raven_connection_string(
        mut self,
        connection_string: RavenConnectionString,
    ) -> Result<Self> {
        add_connection_string(&mut self.record.raven_connection_strings, connection_string)?;
        Ok(self)
    }

    /// Port of `WithConnectionStrings(builder => builder.AddSqlConnectionString(…))`. Fails if
    /// the connection string has no name or one of that name was already added.
    pub fn add_sql_connection_string(
        mut self,
        connection_string: SqlConnectionString,
    ) -> Result<Self> {
        add_connection_string(&mut self.record.sql_connection_strings, connection_string)?;
        Ok(self)
    }

    /// Port of `WithConnectionStrings(builder => builder.AddOlapConnectionString(…))`. Fails
    /// if the connection string has no name or one of that name was already added.
    pub fn add_olap_connection_string(
        mut self,
        connection_string: OlapConnectionString,
    ) -> Result<Self> {
        add_connection_string(&mut self.record.olap_connection_strings, connection_string)?;
        Ok(self)
    }

    /// Port of `WithConnectionStrings(builder => builder.AddElasticSearchConnectionString(…))`.
    /// Fails if the connection string has no name or one of that name was already added.
    pub fn add_elastic_search_connection_string(
        mut self,
        connection_string: ElasticSearchConnectionString,
    ) -> Result<Self> {
        add_connection_string(
            &mut self.record.elastic_search_connection_strings,
            connection_string,
        )?;
        Ok(self)
    }

    /// Port of `WithConnectionStrings(builder => builder.AddQueueConnectionString(…))`. Fails
    /// if the connection string has no name or one of that name was already added.
    pub fn add_queue_connection_string(
        mut self,
        connection_string: QueueConnectionString,
    ) -> Result<Self> {
        add_connection_string(&mut self.record.queue_connection_strings, connection_string)?;
        Ok(self)
    }

    /// Port of `WithConnectionStrings(builder => builder.AddSnowflakeConnectionString(…))`
    /// (RavenDB 7.2). Fails if the connection string has no name or one of that name was
    /// already added.
    pub fn add_snowflake_connection_string(
        mut self,
        connection_string: SnowflakeConnectionString,
    ) -> Result<Self> {
        add_connection_string(
            &mut self.record.snowflake_connection_strings,
            connection_string,
        )?;
        Ok(self)
    }

    /// Port of `WithConnectionStrings(builder => builder.AddAiConnectionString(…))` (RavenDB
    /// 7.2). Fails if the connection string has no name or one of that name was already
    /// added.
    pub fn add_ai_connection_string(
        mut self,
        connection_string: AiConnectionString,
    ) -> Result<Self> {
        add_connection_string(&mut self.record.ai_connection_strings, connection_string)?;
        Ok(self)
    }

    /// Port of `ConfigureClient`.
    pub fn configure_client(mut self, configuration: ClientConfiguration) -> Self {
        self.record.client = Some(configuration);
        self
    }

    /// Port of `ConfigureStudio`.
    pub fn configure_studio(mut self, configuration: StudioConfiguration) -> Self {
        self.record.studio = Some(configuration);
        self
    }

    /// Port of `ConfigureRefresh`.
    pub fn configure_refresh(mut self, configuration: RefreshConfiguration) -> Self {
        self.record.refresh = Some(configuration);
        self
    }

    /// Port of `ConfigureExpiration`.
    pub fn configure_expiration(mut self, configuration: ExpirationConfiguration) -> Self {
        self.record.expiration = Some(configuration);
        self
    }

    /// Port of `ConfigureTimeSeries`.
    pub fn configure_time_series(mut self, configuration: TimeSeriesConfiguration) -> Self {
        self.record.time_series = Some(configuration);
        self
    }

    /// Port of `ToDatabaseRecord`.
    pub fn to_database_record(self) -> DatabaseRecord {
        self.record
    }
}

impl From<DatabaseRecordBuilder> for DatabaseRecord {
    fn from(builder: DatabaseRecordBuilder) -> Self {
        builder.record
    }
}

/// C#'s `Dictionary.Add`: fails on a missing or duplicate key.
fn add_by_name<T>(map: &mut HashMap<String, T>, name: Option<&str>, value: T) -> Result<()> {
    let name =
        name.ok_or_else(|| Error::invalid_argument("Value cannot be null. (Parameter 'key')"))?;
    if map.contains_key(name) {
        return Err(Error::invalid_argument(format!(
            "An item with the same key has already been added. Key: {name}"
        )));
    }
    map.insert(name.to_owned(), value);
    Ok(())
}

/// Adds a connection string by its name (C#'s `Dictionary.Add`).
fn add_connection_string<C: ConnectionString>(
    map: &mut HashMap<String, C>,
    connection_string: C,
) -> Result<()> {
    let name = connection_string.name().map(str::to_owned);
    add_by_name(map, name.as_deref(), connection_string)
}

/// Configures the shards and orchestrators of a sharded database (C#'s
/// `IShardedTopologyConfigurationBuilder`); see [`DatabaseRecordBuilder::sharded`].
#[derive(Debug)]
#[must_use]
pub struct ShardedTopologyConfigurationBuilder {
    sharding: ShardingConfiguration,
}

impl ShardedTopologyConfigurationBuilder {
    /// Port of `Orchestrator(OrchestratorTopology)`.
    pub fn orchestrator_topology(mut self, topology: OrchestratorTopology) -> Self {
        self.sharding
            .orchestrator
            .get_or_insert_with(OrchestratorConfiguration::default)
            .topology = Some(topology);
        self
    }

    /// Port of `Orchestrator(Action<IOrchestratorTopologyConfigurationBuilder>)`: adds nodes to
    /// the orchestrator topology.
    pub fn orchestrator(
        mut self,
        configure: impl FnOnce(TopologyConfigurationBuilder) -> Result<TopologyConfigurationBuilder>,
    ) -> Result<Self> {
        let orchestrator = self
            .sharding
            .orchestrator
            .get_or_insert_with(OrchestratorConfiguration::default);
        let topology = orchestrator.topology.take().map(|t| t.topology);
        let configured = configure(TopologyConfigurationBuilder { topology })?;
        orchestrator.topology = configured.topology.map(OrchestratorTopology::from);
        Ok(self)
    }

    /// Port of `AddShard(shardNumber, DatabaseTopology)`. Fails if the shard was already
    /// added.
    pub fn add_shard_topology(
        mut self,
        shard_number: i32,
        topology: DatabaseTopology,
    ) -> Result<Self> {
        let shards = self.sharding.shards.get_or_insert_with(Default::default);
        if shards.contains_key(&shard_number) {
            return Err(Error::invalid_argument(format!(
                "An item with the same key has already been added. Key: {shard_number}"
            )));
        }
        shards.insert(shard_number, topology);
        Ok(self)
    }

    /// Port of `AddShard(shardNumber, Action<IShardTopologyConfigurationBuilder>)`: adds a
    /// shard and its nodes. Fails if the shard was already added.
    pub fn add_shard(
        self,
        shard_number: i32,
        configure: impl FnOnce(TopologyConfigurationBuilder) -> Result<TopologyConfigurationBuilder>,
    ) -> Result<Self> {
        let configured = configure(TopologyConfigurationBuilder {
            topology: Some(DatabaseTopology::new()),
        })?;
        self.add_shard_topology(shard_number, configured.topology.unwrap_or_default())
    }
}

/// Configures a database topology (C#'s `ITopologyConfigurationBuilder`, and the
/// orchestrator and shard builders of a sharded database); see
/// [`DatabaseRecordBuilder::with_topology`].
#[derive(Debug)]
#[must_use]
pub struct TopologyConfigurationBuilder {
    topology: Option<DatabaseTopology>,
}

impl TopologyConfigurationBuilder {
    /// Port of `AddNode`: adds a member node. Fails if `node_tag` is empty.
    pub fn add_node(mut self, node_tag: impl Into<String>) -> Result<Self> {
        let node_tag = node_tag.into();
        if node_tag.is_empty() {
            return Err(Error::invalid_argument(
                "Value cannot be null or empty. (Parameter 'nodeTag')",
            ));
        }
        self.topology
            .get_or_insert_with(DatabaseTopology::new)
            .members
            .push(node_tag);
        Ok(self)
    }

    /// Port of `EnableDynamicNodesDistribution`.
    pub fn enable_dynamic_nodes_distribution(mut self) -> Result<Self> {
        self.topology
            .get_or_insert_with(DatabaseTopology::new)
            .dynamic_nodes_distribution = true;
        Ok(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_records() {
        assert!(DatabaseRecordBuilder::regular("bad/name").is_err());
        let record = DatabaseRecordBuilder::regular("db")
            .unwrap()
            .with_topology(|t| {
                t.add_node("A")?
                    .add_node("B")?
                    .enable_dynamic_nodes_distribution()
            })
            .unwrap()
            .encrypted()
            .with_lock_mode(DatabaseLockMode::PreventDeletesError)
            .with_settings([("a", "b")])
            .with_postgresql(PostgreSqlConfiguration::new([]))
            .disabled()
            .to_database_record();
        assert!(record.integrations.unwrap().postgre_sql.is_some());
        let topology = record.topology.as_ref().unwrap();
        assert_eq!(topology.members, ["A", "B"]);
        assert!(topology.dynamic_nodes_distribution);
        assert!(record.encrypted && record.disabled);
        assert!(
            DatabaseRecordBuilder::regular("db")
                .unwrap()
                .with_topology(|t| t.add_node(""))
                .is_err()
        );
    }

    #[test]
    fn builds_sharded_records() {
        let record = DatabaseRecordBuilder::sharded("db", |s| {
            s.orchestrator(|o| o.add_node("A")?.add_node("B"))?
                .add_shard(0, |t| t.add_node("A"))?
                .add_shard_topology(1, DatabaseTopology::new())?
                .add_shard(2, Ok)
        })
        .unwrap()
        .to_database_record();
        assert!(record.is_sharded());
        assert!(record.topology.is_none());
        let sharding = record.sharding.as_ref().unwrap();
        let orchestrator = sharding
            .orchestrator
            .as_ref()
            .unwrap()
            .topology
            .as_ref()
            .unwrap();
        assert_eq!(orchestrator.members, ["A", "B"]);
        assert_eq!(sharding.shards.as_ref().unwrap().len(), 3);
        assert!(!record.validate_topology_nodes());
        assert_eq!(record.topologies()[0].0, "db$0");

        let error = DatabaseRecordBuilder::sharded("db", Ok).unwrap_err();
        assert!(error.to_string().contains("At least one shard is required"));
        assert!(
            DatabaseRecordBuilder::sharded("db", |s| s.add_shard(0, Ok)?.add_shard(0, Ok)).is_err()
        );
        assert!(
            DatabaseRecordBuilder::sharded("db", |s| s.add_shard(0, |t| t.add_node(""))).is_err()
        );
    }

    #[test]
    fn adds_the_configurations_of_the_other_areas() {
        use crate::documents::operations::backups::{
            BackupConfiguration, BackupType, LocalSettings,
        };

        let mut index = IndexDefinition::new();
        index.name = "Users/ByName".to_owned();
        let record = DatabaseRecordBuilder::regular("db")
            .unwrap()
            .with_sorters([SorterDefinition::new("MySorter", "code")])
            .unwrap()
            .with_analyzers([AnalyzerDefinition::new("MyAnalyzer", "code")])
            .unwrap()
            .with_indexes([index])
            .unwrap()
            .with_indexes([])
            .unwrap()
            .configure_revisions(RevisionsConfiguration::new())
            .configure_revisions_bin(RevisionsBinConfiguration::default())
            .add_periodic_backup(PeriodicBackupConfiguration::new(
                "nightly",
                BackupConfiguration::local(BackupType::Backup, "/backups"),
            ))
            .add_raven_etl(RavenEtlConfiguration::default())
            .add_sql_etl(SqlEtlConfiguration::default())
            .add_elastic_search_etl(ElasticSearchEtlConfiguration::default())
            .add_olap_etl(OlapEtlConfiguration::default())
            .add_queue_etl(QueueEtlConfiguration::default())
            .add_external_replication(ExternalReplication::default())
            .add_pull_replication_sink(PullReplicationAsSink::default())
            .add_pull_replication_hub(PullReplicationDefinition::default())
            .add_raven_connection_string(RavenConnectionString::new("raven", "dst", ["http://a"]))
            .unwrap()
            .configure_client(ClientConfiguration::default())
            .configure_studio(StudioConfiguration::default())
            .configure_refresh(RefreshConfiguration::default())
            .configure_expiration(ExpirationConfiguration::default())
            .configure_time_series(TimeSeriesConfiguration::default())
            .to_database_record();
        assert!(record.sorters.contains_key("MySorter"));
        assert!(record.analyzers.contains_key("MyAnalyzer"));
        assert!(
            record
                .indexes
                .as_ref()
                .unwrap()
                .contains_key("Users/ByName")
        );
        assert!(record.revisions.is_some() && record.revisions_bin.is_some());
        assert_eq!(record.periodic_backups[0].name.as_deref(), Some("nightly"));
        assert_eq!(record.raven_etls.len(), 1);
        assert_eq!(record.sql_etls.len(), 1);
        assert_eq!(record.elastic_search_etls.len(), 1);
        assert_eq!(record.olap_etls.len(), 1);
        assert_eq!(record.queue_etls.len(), 1);
        assert_eq!(record.external_replications.len(), 1);
        assert_eq!(record.sink_pull_replications.len(), 1);
        assert_eq!(record.hub_pull_replications.len(), 1);
        assert!(record.raven_connection_strings.contains_key("raven"));
        assert!(record.client.is_some() && record.studio.is_some());
        assert!(record.refresh.is_some() && record.expiration.is_some());
        assert!(record.time_series.is_some());

        // Names are keys, as in C#'s dictionaries.
        let builder = DatabaseRecordBuilder::regular("db").unwrap();
        assert!(
            builder
                .clone()
                .with_sorters([SorterDefinition::default()])
                .is_err()
        );
        assert!(
            builder
                .clone()
                .with_analyzers([
                    AnalyzerDefinition::new("a", "x"),
                    AnalyzerDefinition::new("a", "y"),
                ])
                .is_err()
        );
        assert!(
            builder
                .clone()
                .add_sql_connection_string(SqlConnectionString::default())
                .is_err()
        );
        let error = builder
            .add_olap_connection_string(OlapConnectionString::local(
                "olap",
                LocalSettings::new("/olap"),
            ))
            .unwrap()
            .add_olap_connection_string(OlapConnectionString::local(
                "olap",
                LocalSettings::new("/olap"),
            ))
            .unwrap_err();
        assert!(error.to_string().contains("Key: olap"), "{error}");
    }
}
