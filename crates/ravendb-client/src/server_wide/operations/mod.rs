//! Port of `Raven.Client.ServerWide.Operations`: operations on the server or cluster, sent
//! with [`ServerOperationExecutor`] (`store.maintenance().server()`).
//!
//! Owned by the server operations work (agent c), which adds the remaining operations one
//! file each.

mod build_number;
mod create_database;
mod delete_databases;
mod get_database_names;
mod server_operation_executor;

pub use build_number::BuildNumber;
pub use create_database::{CreateDatabaseCommand, CreateDatabaseOperation, DatabasePutResult};
pub use delete_databases::{
    DeleteDatabaseCommand, DeleteDatabaseResult, DeleteDatabasesOperation,
    DeleteDatabasesParameters,
};
pub use get_database_names::{GetDatabaseNamesCommand, GetDatabaseNamesOperation};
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
