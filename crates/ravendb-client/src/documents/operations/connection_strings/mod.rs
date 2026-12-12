//! Port of `Raven.Client.Documents.Operations.ConnectionStrings`: the connection strings that
//! ETL tasks, queue sinks, CDC sinks and AI tasks use, and the operations that put, read and
//! remove them.
//!
//! The connection string types live with their ETL targets, as in C#:
//! [`RavenConnectionString`](crate::documents::operations::etl::RavenConnectionString),
//! [`SqlConnectionString`](crate::documents::operations::etl::sql::SqlConnectionString),
//! [`OlapConnectionString`](crate::documents::operations::etl::olap::OlapConnectionString),
//! [`ElasticSearchConnectionString`](crate::documents::operations::etl::elastic_search::ElasticSearchConnectionString),
//! [`QueueConnectionString`](crate::documents::operations::etl::queue::QueueConnectionString),
//! [`SnowflakeConnectionString`](crate::documents::operations::etl::snowflake::SnowflakeConnectionString)
//! and [`AiConnectionString`](crate::documents::operations::ai::AiConnectionString).

mod connection_string;
mod get;
mod put;
mod remove;

pub(crate) use connection_string::UsedBy;
pub use connection_string::{ConnectionString, ConnectionStringType};
pub use get::{
    GetConnectionStringsCommand, GetConnectionStringsOperation, GetConnectionStringsResult,
};
pub use put::{
    PutConnectionStringCommand, PutConnectionStringOperation, PutConnectionStringResult,
};
pub use remove::{
    RemoveConnectionStringCommand, RemoveConnectionStringOperation, RemoveConnectionStringResult,
};

#[cfg(test)]
mod fixture_tests;
