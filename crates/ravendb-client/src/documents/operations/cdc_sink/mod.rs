//! Port of `Raven.Client.Documents.Operations.CdcSink` (7.2): CDC sinks, which read the change
//! stream of a relational database (PostgreSQL, SQL Server or MySQL) and write its rows as
//! documents, and the operations that add and update them. A sink reads through a
//! [`SqlConnectionString`](crate::documents::operations::etl::sql::SqlConnectionString).
//!
//! Before adding a sink, [`schema`] reads the source database's tables, and
//! [`test`](mod@test) previews a mapping and runs a sink dry.

mod configuration;
mod operations;
pub mod schema;
mod state;
pub mod test;
mod to_json;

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
