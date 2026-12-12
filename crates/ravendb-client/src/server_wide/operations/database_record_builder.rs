//! Port of `Raven.Client/ServerWide/Operations/DatabaseRecordBuilder.cs`.
//!
//! Partial: regular and sharded databases with their topology, replication factor, state,
//! lock mode, document compression and settings. The configurations of later phases
//! (sorters, analyzers, indexes, revisions, client and studio configuration, refresh,
//! expiration and time series in Phase 4; ETL, backups, replication and connection strings in
//! Phase 7) are not ported yet; set those fields on the [`DatabaseRecord`] directly.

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
}
