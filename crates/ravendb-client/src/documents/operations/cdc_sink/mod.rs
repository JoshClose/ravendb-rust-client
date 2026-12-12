//! Port of `Raven.Client.Documents.Operations.CdcSink` (7.2): CDC sinks, which read the change
//! stream of a relational database (PostgreSQL, SQL Server or MySQL) and write its rows as
//! documents, and the operations that add and update them. A sink reads through a
//! [`SqlConnectionString`](crate::documents::operations::etl::sql::SqlConnectionString).
//!
//! Deferred: the schema and test operations (`GetCdcSinkSchemaOperation`,
//! `TestCdcSinkOperation`, `TestCdcSinkMappingOperation`, `VerifyCdcSinkOperation` and their
//! request and result types), which need a source database to run against.

mod configuration;
mod operations;
mod state;

pub use configuration::{
    CdcColumnMapping, CdcColumnType, CdcSinkConfiguration, CdcSinkEmbeddedTableConfig,
    CdcSinkLinkedTableConfig, CdcSinkOnDeleteConfig, CdcSinkPostgresSettings, CdcSinkRelationType,
    CdcSinkTableConfig,
};
pub use operations::{
    AddCdcSinkOperation, AddCdcSinkOperationResult, CdcSinkCommand, CdcSinkOperationResult,
    UpdateCdcSinkOperation, UpdateCdcSinkOperationResult,
};
pub use state::{CdcSinkProcessState, CdcSinkTableLoadState, CdcSinkTaskState};

#[cfg(test)]
mod fixture_tests;
