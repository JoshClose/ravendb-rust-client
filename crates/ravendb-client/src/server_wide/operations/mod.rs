//! Port of `Raven.Client.ServerWide.Operations`: operations on the server or cluster, sent
//! with [`ServerOperationExecutor`] (`store.maintenance().server()`).
//!
//! The database lifecycle (create, update, delete, topology, state, lock mode), certificates,
//! logs, traffic watch, server-wide configuration, tasks and connection strings, migration and
//! integrations. The
//! cluster commands are in [`commands::cluster`](super::commands::cluster) and sharding in
//! [`sharding`](super::sharding).

pub mod analyzers;
mod build_number;
pub mod certificates;
mod compact_database;
mod compaction;
pub mod configuration;
mod conflicts;
pub mod connection_strings;
mod create_database;
mod database_nodes;
mod database_record_builder;
mod database_state;
mod database_topology;
mod databases_info;
mod delete_databases;
pub mod documents_compression;
mod get_build_number;
mod get_database_names;
mod get_database_record;
mod get_server_wide_operation_state;
pub mod integrations;
pub mod logs;
pub mod migration;
pub mod ongoing_tasks;
mod os_info;
mod restore_backup;
mod restore_result;
mod server_operation_executor;
pub mod sorters;
pub mod traffic_watch;
mod update_database;

pub use build_number::BuildNumber;
pub use compact_database::{CompactDatabaseCommand, CompactDatabaseOperation};
pub use compaction::{CompactionProgress, CompactionResult, IndexOptimizeResult};
pub use conflicts::{
    ConfigureRevisionsForConflictsCommand, ConfigureRevisionsForConflictsOperation,
    ConfigureRevisionsForConflictsResult, ModifyConflictSolverCommand,
    ModifyConflictSolverOperation, ModifySolverResult,
};
pub use create_database::{CreateDatabaseCommand, CreateDatabaseOperation, DatabasePutResult};
pub use database_nodes::{
    AddDatabaseNodeCommand, AddDatabaseNodeOperation, PromoteDatabaseNodeCommand,
    PromoteDatabaseNodeOperation, ReorderDatabaseMembersCommand, ReorderDatabaseMembersOperation,
    ReorderDatabaseMembersParameters,
};
pub use database_record_builder::{
    DatabaseRecordBuilder, ShardedTopologyConfigurationBuilder, TopologyConfigurationBuilder,
};
pub use database_state::{
    DisableDatabaseToggleResult, SetDatabasesLockCommand, SetDatabasesLockOperation,
    SetDatabasesLockParameters, ToggleDatabasesStateCommand, ToggleDatabasesStateOperation,
    ToggleDatabasesStateParameters,
};
pub use database_topology::{
    ModifyDatabaseTopologyCommand, ModifyDatabaseTopologyOperation, ModifyDatabaseTopologyResult,
    SetDatabaseDynamicDistributionCommand, SetDatabaseDynamicDistributionOperation,
};
pub use databases_info::{
    BackupInfo, DatabaseGroupNodeStatus, DatabaseInfo, DatabasesInfo, DiskSpaceResult,
    IoStatsResult, MountPointUsage, NodeId, NodesTopology,
};
pub use delete_databases::{
    DeleteDatabaseCommand, DeleteDatabaseResult, DeleteDatabasesOperation,
    DeleteDatabasesParameters,
};
pub use get_build_number::{GetBuildNumberCommand, GetBuildNumberOperation};
pub use get_database_names::{GetDatabaseNamesCommand, GetDatabaseNamesOperation};
pub use get_database_record::{GetDatabaseRecordCommand, GetDatabaseRecordOperation};
pub use get_server_wide_operation_state::{
    GetServerWideOperationStateCommand, GetServerWideOperationStateOperation,
};
pub use os_info::{OsInfo, OsType};
pub use restore_backup::{RestoreBackupCommand, RestoreBackupOperation};
pub use restore_result::{RestoreProgress, RestoreResult};
pub use server_operation_executor::ServerOperationExecutor;
pub use update_database::{
    UpdateDatabaseOperation, UpdateUnusedDatabasesCommand, UpdateUnusedDatabasesOperation,
};

use crate::documents::conventions::DocumentConventions;
use crate::exceptions::Result;
use crate::http::RavenCommand;

/// An operation on the server or cluster (C#'s `IServerOperation<T>`).
pub trait ServerOperation: Send + Sync {
    /// The command the operation runs.
    type Command: RavenCommand;

    /// Port of `GetCommand`.
    fn get_command(&self, conventions: &DocumentConventions) -> Result<Self::Command>;
}

impl<O: ServerOperation + ?Sized> ServerOperation for &O {
    type Command = O::Command;

    fn get_command(&self, conventions: &DocumentConventions) -> Result<Self::Command> {
        (**self).get_command(conventions)
    }
}
