//! Port of `Raven.Client.ServerWide.Operations`: operations on the server or cluster, sent
//! with [`ServerOperationExecutor`] (`store.maintenance().server()`).
//!
//! Phase 1 has the database lifecycle the tests need (create, delete, record, names), the
//! build number, compaction and the server-wide operation state; Phase 5 adds the rest.

mod build_number;
mod compact_database;
mod create_database;
mod database_record_builder;
mod delete_databases;
mod get_build_number;
mod get_database_names;
mod get_database_record;
mod get_server_wide_operation_state;
mod restore_backup;
mod server_operation_executor;

pub use build_number::BuildNumber;
pub use compact_database::{CompactDatabaseCommand, CompactDatabaseOperation};
pub use create_database::{CreateDatabaseCommand, CreateDatabaseOperation, DatabasePutResult};
pub use database_record_builder::{DatabaseRecordBuilder, TopologyConfigurationBuilder};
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
pub use restore_backup::{RestoreBackupCommand, RestoreBackupOperation};
pub use server_operation_executor::ServerOperationExecutor;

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
