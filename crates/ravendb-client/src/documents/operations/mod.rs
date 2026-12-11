//! Port of `Raven.Client.Documents.Operations`: operations are factories for commands, sent
//! through the executors on the store (ADR-0007).
//!
//! | C# | Rust |
//! |---|---|
//! | `IOperation<T>` | [`Operation`] |
//! | `IMaintenanceOperation<T>` | [`MaintenanceOperation`] |
//! | `OperationExecutor` | [`OperationExecutor`] |
//! | `MaintenanceOperationExecutor` | [`MaintenanceOperationExecutor`] |
//! | `Operation` (the handle for long-running operations) | [`OperationHandle`] |
//! | `OperationIdResult` | [`OperationIdResult`] |
//!
//! Owned by the operations work (agent c), except `configuration` and
//! `database_health_check` operations, which belong to the request-executor work (agent a).

pub mod configuration;
pub(crate) mod database_health_check;
mod maintenance_operation_executor;
mod operation;
mod operation_executor;

pub use maintenance_operation_executor::MaintenanceOperationExecutor;
pub use operation::{OperationHandle, OperationIdResult};
pub use operation_executor::OperationExecutor;

use crate::documents::DocumentStore;
use crate::documents::conventions::DocumentConventions;
use crate::exceptions::Result;
use crate::http::{HttpCache, RavenCommand};

/// An operation on a database's documents (C#'s `IOperation<T>`), sent with
/// [`OperationExecutor::send`].
pub trait Operation: Send + Sync {
    /// The command the operation runs.
    type Command: RavenCommand;

    /// Port of `GetCommand`.
    fn get_command(
        &self,
        store: &DocumentStore,
        conventions: &DocumentConventions,
        cache: &HttpCache,
    ) -> Result<Self::Command>;
}

/// An administrative operation on a database (C#'s `IMaintenanceOperation<T>`), sent with
/// [`MaintenanceOperationExecutor::send`].
pub trait MaintenanceOperation: Send + Sync {
    /// The command the operation runs.
    type Command: RavenCommand;

    /// Port of `GetCommand`.
    fn get_command(&self, conventions: &DocumentConventions) -> Result<Self::Command>;
}

impl<O: Operation + ?Sized> Operation for &O {
    type Command = O::Command;

    fn get_command(
        &self,
        store: &DocumentStore,
        conventions: &DocumentConventions,
        cache: &HttpCache,
    ) -> Result<Self::Command> {
        (**self).get_command(store, conventions, cache)
    }
}

impl<O: MaintenanceOperation + ?Sized> MaintenanceOperation for &O {
    type Command = O::Command;

    fn get_command(&self, conventions: &DocumentConventions) -> Result<Self::Command> {
        (**self).get_command(conventions)
    }
}
