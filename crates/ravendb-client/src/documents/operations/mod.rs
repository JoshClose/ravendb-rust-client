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
//! | `OperationState`, `IOperationResult`, `IOperationProgress` | [`OperationState`], [`OperationResult`], [`OperationProgress`] |
//!
//! Owned by the operations work (agent c), except `configuration` and
//! `database_health_check` operations, which belong to the request-executor work (agent a),
//! and the ongoing tasks of Phase 7 (`backups`, `connection_strings`, `etl`, `ongoing_tasks`,
//! `queue_sink`, `replication`).

pub mod backups;
mod by_query;
pub mod configuration;
pub mod connection_strings;
pub mod counters;
pub(crate) mod database_health_check;
pub mod etl;
pub(crate) mod get_operation_state;
pub mod identities;
mod maintenance_operation_executor;
pub mod ongoing_tasks;
mod operation;
mod operation_executor;
mod operation_state;
mod patch_request;
pub mod queue_sink;
pub mod replication;
mod statistics;
#[cfg(test)]
pub(crate) mod task_fixtures;
pub mod time_series;

pub use by_query::{
    DeleteByQueryCommand, DeleteByQueryOperation, PatchByQueryCommand, PatchByQueryOperation,
};
pub use get_operation_state::{GetOperationStateCommand, GetOperationStateOperation};
pub use maintenance_operation_executor::MaintenanceOperationExecutor;
pub use operation::{OperationHandle, OperationIdResult};
pub use operation_executor::OperationExecutor;
pub use operation_state::{
    BulkInsertProgress, BulkOperationResult, DeterminateProgress, IndeterminateProgress,
    IndeterminateProgressCount, OperationExceptionResult, OperationMultipleExceptionsResult,
    OperationProgress, OperationResult, OperationState, OperationStatus,
};
pub use patch_request::PatchRequest;
pub use statistics::{
    DatabaseStatistics, GetStatisticsCommand, GetStatisticsOperation, IndexInformation,
};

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
