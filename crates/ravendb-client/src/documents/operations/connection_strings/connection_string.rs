//! Port of `Raven.Client/Documents/Operations/ConnectionStrings/ConnectionString.cs`
//! (`ConnectionString` and `ConnectionStringType`).
//!
//! C#'s abstract `ConnectionString` class becomes the [`ConnectionString`] trait, implemented
//! by each connection string type. Not ported: `ToAuditJson` and `IsEqual` (the server uses
//! them to log and compare connection strings) and the internal `GetConnectionStringType`.

use crate::exceptions::Result;
use crate::util::macros::server_enum;
use serde::Serialize;
use serde::de::DeserializeOwned;

server_enum! {
    /// Port of `ConnectionStringType`.
    pub enum ConnectionStringType {
        /// `None`.
        None,
        /// `Raven`: [`RavenConnectionString`](crate::documents::operations::etl::RavenConnectionString).
        Raven,
        /// `Sql`: [`SqlConnectionString`](crate::documents::operations::etl::sql::SqlConnectionString).
        Sql,
        /// `Olap`: [`OlapConnectionString`](crate::documents::operations::etl::olap::OlapConnectionString).
        Olap,
        /// `ElasticSearch`: [`ElasticSearchConnectionString`](crate::documents::operations::etl::elastic_search::ElasticSearchConnectionString).
        ElasticSearch,
        /// `Queue`: [`QueueConnectionString`](crate::documents::operations::etl::queue::QueueConnectionString).
        Queue,
    }
}

/// A connection string: what an ETL task or a queue sink connects to (C#'s abstract
/// `ConnectionString` class).
///
/// Implemented by [`RavenConnectionString`](crate::documents::operations::etl::RavenConnectionString),
/// [`SqlConnectionString`](crate::documents::operations::etl::sql::SqlConnectionString),
/// [`OlapConnectionString`](crate::documents::operations::etl::olap::OlapConnectionString),
/// [`ElasticSearchConnectionString`](crate::documents::operations::etl::elastic_search::ElasticSearchConnectionString)
/// and [`QueueConnectionString`](crate::documents::operations::etl::queue::QueueConnectionString).
pub trait ConnectionString: Serialize + DeserializeOwned + Clone + Send + Sync + 'static {
    /// Port of `Name`.
    fn name(&self) -> Option<&str>;

    /// Port of `Type`.
    fn connection_string_type(&self) -> ConnectionStringType;

    /// Port of `ValidateImpl`: adds what is wrong with the connection string to `errors`.
    #[doc(hidden)]
    fn validate_impl(&mut self, errors: &mut Vec<String>) -> Result<()>;

    /// Port of `Validate`: adds what is wrong with the connection string to `errors` and
    /// returns whether it is valid. Like C#, it trims the URLs of RavenDB and Elasticsearch
    /// connection strings. Fails where C# throws (a queue connection string without a broker
    /// type).
    fn validate(&mut self, errors: &mut Vec<String>) -> Result<bool> {
        let count = errors.len();
        self.validate_impl(errors)?;
        Ok(count == errors.len())
    }
}
