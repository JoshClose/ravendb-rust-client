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
//! | `OperationStatusChange`, `OperationStatusFetchMode` | [`OperationStatusChange`], [`OperationStatusFetchMode`] |
//! | `OperationState`, `IOperationResult`, `IOperationProgress` | [`OperationState`], [`OperationResult`], [`OperationProgress`] |
//! | `GetEssentialStatisticsOperation`, `GetDetailedStatisticsOperation` | [`GetEssentialStatisticsOperation`], [`GetDetailedStatisticsOperation`] |
//! | `GetCollectionStatisticsOperation`, `GetDetailedCollectionStatisticsOperation` | [`GetCollectionStatisticsOperation`], [`GetDetailedCollectionStatisticsOperation`] |
//! | `GetCollectionRevisionsStatisticsOperation`, `CollectionRevisionsStatistics` (7.2) | [`GetCollectionRevisionsStatisticsOperation`], [`CollectionRevisionsStatistics`] |
//! | `PatchOperation`, `PatchOperation<TEntity>`, `PatchResult`, `PatchStatus` | [`PatchOperation`] (with [`OperationExecutor::send_patch`] and [`send_patch_for`](OperationExecutor::send_patch_for)), [`PatchResult`], [`PatchStatus`] |
//! | `JsonPatchOperation`, `JsonPatchResult` | [`JsonPatchOperation`], [`JsonPatchResult`] |
//!
//! Owned by the operations work (agent c), except `configuration` and
//! `database_health_check` operations, which belong to the request-executor work (agent a),
//! and the ongoing tasks of Phase 7 (`backups`, `connection_strings`, `etl`, `ongoing_tasks`,
//! `queue_sink`, `replication`).

pub mod ai;
pub mod analyzers;
pub mod attachments;
pub mod backups;
mod by_query;
pub mod cdc_sink;
mod collection_revisions_statistics;
mod collection_statistics;
pub mod compare_exchange;
pub mod configuration;
pub mod connection_strings;
pub mod counters;
pub mod data_archival;
pub(crate) mod database_health_check;
mod database_statistics;
#[cfg(test)]
mod document_fixture_tests;
pub mod etl;
pub mod expiration;
#[cfg(test)]
pub(crate) mod fixture_support;
pub(crate) mod get_operation_state;
pub mod identities;
pub mod indexes;
pub mod integrations;
mod json_patch;
mod maintenance_operation_executor;
pub mod ongoing_tasks;
mod operation;
mod operation_executor;
mod operation_state;
mod patch;
mod patch_request;
pub mod queue_sink;
pub mod refresh;
pub mod replication;
pub(crate) mod results_response;
pub mod revisions;
#[cfg(test)]
mod settings_fixture_tests;
pub mod sorters;
mod statistics;
#[cfg(test)]
pub(crate) mod task_fixtures;
pub mod time_series;
pub mod transactions_recording;

pub use by_query::{
    DeleteByQueryCommand, DeleteByQueryOperation, PatchByQueryCommand, PatchByQueryOperation,
};
pub use collection_revisions_statistics::{
    CollectionRevisionsStatistics, GetCollectionRevisionsStatisticsCommand,
    GetCollectionRevisionsStatisticsOperation,
};
pub use collection_statistics::{
    CollectionDetails, CollectionStatistics, DetailedCollectionStatistics,
    GetCollectionStatisticsCommand, GetCollectionStatisticsOperation,
    GetDetailedCollectionStatisticsCommand, GetDetailedCollectionStatisticsOperation,
};
pub use database_statistics::{
    DetailedDatabaseStatistics, EssentialDatabaseStatistics, EssentialIndexInformation,
    GetDetailedStatisticsCommand, GetDetailedStatisticsOperation, GetEssentialStatisticsCommand,
    GetEssentialStatisticsOperation,
};
pub use get_operation_state::{GetOperationStateCommand, GetOperationStateOperation};
pub use json_patch::{JsonPatchCommand, JsonPatchOperation};
pub use maintenance_operation_executor::MaintenanceOperationExecutor;
pub use operation::{
    OperationHandle, OperationIdResult, OperationStatusChange, OperationStatusFetchMode,
};
pub use operation_executor::OperationExecutor;
pub use operation_state::{
    BulkInsertProgress, BulkOperationResult, DeterminateProgress, IndeterminateProgress,
    IndeterminateProgressCount, OperationExceptionResult, OperationMultipleExceptionsResult,
    OperationProgress, OperationResult, OperationState, OperationStatus,
};
pub use patch::{
    JsonPatchResult, PatchCommand, PatchOperation, PatchOperationResult, PatchResult, PatchStatus,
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
