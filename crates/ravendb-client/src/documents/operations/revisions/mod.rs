//! Port of `Raven.Client.Documents.Operations.Revisions`: revisions configuration, reading,
//! deleting and reverting revisions, and the long-running revisions operations.
//!
//! | C# | Rust |
//! |---|---|
//! | `RevisionsConfiguration`, `RevisionsCollectionConfiguration`, `RevisionsBinConfiguration` | [`RevisionsConfiguration`], [`RevisionsCollectionConfiguration`], [`RevisionsBinConfiguration`] |
//! | `ConfigureRevisionsOperation`, `ConfigureRevisionsOperationResult` | [`ConfigureRevisionsOperation`], [`ConfigureRevisionsOperationResult`] |
//! | `ConfigureRevisionsBinCleanerOperation`, `ConfigureRevisionsBinCleanerOperationResult` | [`ConfigureRevisionsBinCleanerOperation`], [`ConfigureRevisionsBinCleanerOperationResult`] |
//! | `GetRevisionsOperation<T>`, `.Parameters`, `RevisionsResult<T>` | [`GetRevisionsOperation`], [`GetRevisionsParameters`], [`RevisionsResult`] |
//! | `DeleteRevisionsOperation`, `.Result` | [`DeleteRevisionsOperation`], [`DeleteRevisionsResult`] |
//! | `RevertRevisionsByIdOperation` | [`RevertRevisionsByIdOperation`] |
//! | `EnforceRevisionsConfigurationOperation`, `.Parameters` | [`EnforceRevisionsConfigurationOperation`], [`EnforceRevisionsConfigurationParameters`] |
//! | `AdoptOrphanedRevisionsOperation`, `.Parameters` | [`AdoptOrphanedRevisionsOperation`], [`AdoptOrphanedRevisionsParameters`] |
//! | `RevisionsOperationParameters`, `RevisionsOperationContinuationParameters` | [`RevisionsOperationParameters`], [`RevisionsOperationContinuationParameters`] |
//! | `EnforceConfigurationResult`, `AdoptOrphanedRevisionsResult`, `RevertResult` | [`EnforceConfigurationResult`], [`AdoptOrphanedRevisionsResult`], [`RevertResult`] |
//! | `RevisionIncludeResult` | [`RevisionIncludeResult`] |
//!
//! The raw commands (`GetRevisionsCommand`, `GetRevisionsBinEntryCommand`, …) are in
//! [`documents::commands`](crate::documents::commands).

mod adopt_orphaned;
mod configuration;
mod configure;
mod continuable;
mod delete_revisions;
mod enforce_configuration;
#[cfg(test)]
mod fixture_tests;
mod get_revisions;
mod parameters;
mod results;
mod revert_revisions_by_id;

pub use adopt_orphaned::{
    AdoptOrphanedRevisionsCommand, AdoptOrphanedRevisionsOperation,
    AdoptOrphanedRevisionsParameters,
};
pub use configuration::{
    RevisionsBinConfiguration, RevisionsCollectionConfiguration, RevisionsConfiguration,
};
pub use configure::{
    ConfigureRevisionsBinCleanerCommand, ConfigureRevisionsBinCleanerOperation,
    ConfigureRevisionsBinCleanerOperationResult, ConfigureRevisionsCommand,
    ConfigureRevisionsOperation, ConfigureRevisionsOperationResult,
};
pub use delete_revisions::{DeleteRevisionsOperation, DeleteRevisionsResult};
pub use enforce_configuration::{
    EnforceRevisionsConfigurationCommand, EnforceRevisionsConfigurationOperation,
    EnforceRevisionsConfigurationParameters,
};
pub use get_revisions::{
    GetRevisionsOperation, GetRevisionsParameters, GetRevisionsResultCommand, RevisionsResult,
};
pub use parameters::{RevisionsOperationContinuationParameters, RevisionsOperationParameters};
pub use results::{
    AdoptOrphanedRevisionsResult, EnforceConfigurationResult, RevertResult, RevisionIncludeResult,
};
pub use revert_revisions_by_id::RevertRevisionsByIdOperation;
