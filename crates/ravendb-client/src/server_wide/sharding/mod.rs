//! Port of `Raven.Client.ServerWide.Sharding`: the sharding configuration of a database
//! record and the operations that change it (shards, orchestrators, prefixed sharding).
//!
//! Create a sharded database with
//! [`DatabaseRecordBuilder::sharded`](crate::server_wide::operations::DatabaseRecordBuilder::sharded),
//! then send operations to one shard with
//! [`MaintenanceOperationExecutor::for_shard`](crate::documents::operations::MaintenanceOperationExecutor::for_shard).

mod add_database_shard;
mod configuration;
mod orchestrator_topology;
mod prefixed;
pub(crate) mod shard_helper;

pub use add_database_shard::{
    AddDatabaseShardCommand, AddDatabaseShardOperation, AddDatabaseShardResult,
};
pub use configuration::{
    MigrationStatus, OrchestratorConfiguration, OrchestratorTopology, PrefixedShardingSetting,
    ShardBucketMigration, ShardBucketRange, ShardingConfiguration,
};
pub use orchestrator_topology::{
    AddNodeToOrchestratorTopologyOperation, ModifyOrchestratorTopologyCommand,
    ModifyOrchestratorTopologyResult, RemoveNodeFromOrchestratorTopologyOperation,
};
pub use prefixed::{
    AddPrefixedShardingSettingOperation, DeletePrefixedShardingSettingOperation,
    PrefixedShardingCommand, UpdatePrefixedShardingSettingOperation,
};
pub use shard_helper::NUMBER_OF_BUCKETS;
