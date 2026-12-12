//! Port of `Raven.Client/Documents/Operations/ConnectionStrings/ConnectionString.cs`
//! (`ConnectionString` and `ConnectionStringType`).
//!
//! C#'s abstract `ConnectionString` class becomes the [`ConnectionString`] trait, implemented
//! by each connection string type. Not ported: `ToAuditJson` and `IsEqual` (the server uses
//! them to log and compare connection strings) and the internal `GetConnectionStringType`.
//!
//! C#'s internal `UsedBy` (with `ConnectionStringUsage` and `ConnectionStringUsageKind`) lists
//! the tasks and AI agents that use a connection string: the server fills it in when it returns
//! connection strings to the Studio and never stores it. C# writes it, empty, whenever it sends
//! a connection string; each Rust type does the same through the private `UsedBy` marker and
//! ignores it when reading.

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
        /// `Snowflake`: [`SnowflakeConnectionString`](crate::documents::operations::etl::snowflake::SnowflakeConnectionString).
        Snowflake,
        /// `Ai`: [`AiConnectionString`](crate::documents::operations::ai::AiConnectionString).
        Ai,
    }
}

/// C#'s internal `UsedBy` list as a connection string sends it: always empty (the server fills
/// it in only in what it returns, and ignores it in what it stores). Never read.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct UsedBy;

impl Serialize for UsedBy {
    fn serialize<S: serde::Serializer>(
        &self,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        use serde::ser::SerializeSeq;
        serializer.serialize_seq(Some(0))?.end()
    }
}

/// A connection string: what an ETL task or a queue sink connects to (C#'s abstract
/// `ConnectionString` class).
///
/// Implemented by [`RavenConnectionString`](crate::documents::operations::etl::RavenConnectionString),
/// [`SqlConnectionString`](crate::documents::operations::etl::sql::SqlConnectionString),
/// [`OlapConnectionString`](crate::documents::operations::etl::olap::OlapConnectionString),
/// [`ElasticSearchConnectionString`](crate::documents::operations::etl::elastic_search::ElasticSearchConnectionString)
/// [`QueueConnectionString`](crate::documents::operations::etl::queue::QueueConnectionString),
/// [`SnowflakeConnectionString`](crate::documents::operations::etl::snowflake::SnowflakeConnectionString)
/// and [`AiConnectionString`](crate::documents::operations::ai::AiConnectionString).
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
