//! Port of `Raven.Client.Documents.Operations.ETL`: ETL configurations and transformation
//! scripts for every target of 7.2 (RavenDB, SQL, OLAP, Elasticsearch, Snowflake, and queues:
//! Kafka, RabbitMQ, Azure Queue Storage, Amazon SQS, Azure Service Bus), and the operations
//! that add, update and reset ETL tasks.
//!
//! Each target has its configuration type and connection string type:
//!
//! | Target | Configuration | Connection string |
//! |---|---|---|
//! | RavenDB | [`RavenEtlConfiguration`] | [`RavenConnectionString`] |
//! | SQL | [`sql::SqlEtlConfiguration`] | [`sql::SqlConnectionString`] |
//! | OLAP | [`olap::OlapEtlConfiguration`] | [`olap::OlapConnectionString`] |
//! | Elasticsearch | [`elastic_search::ElasticSearchEtlConfiguration`] | [`elastic_search::ElasticSearchConnectionString`] |
//! | Snowflake | [`snowflake::SnowflakeEtlConfiguration`] | [`snowflake::SnowflakeConnectionString`] |
//! | Kafka, RabbitMQ, Azure Queue Storage, Amazon SQS, Azure Service Bus | [`queue::QueueEtlConfiguration`] | [`queue::QueueConnectionString`] |
//!
//! The AI tasks (embeddings generation and GenAI) are ETL tasks too, with their own operations:
//! see [`ai`](crate::documents::operations::ai).
//!
//! Not ported: `EtlConfigurationCompareDifferences`, an internal flags enum the server uses
//! to compare configurations.

mod add;
pub(crate) mod configuration;
pub mod elastic_search;
mod etl_type;
pub mod olap;
mod process_state;
pub mod queue;
mod raven;
mod reset;
pub mod snowflake;
pub mod sql;
mod transformation;
mod update;

pub use add::{AddEtlCommand, AddEtlOperation, AddEtlOperationResult};
pub use configuration::EtlConfiguration;
pub use etl_type::EtlType;
pub use process_state::EtlProcessState;
pub use raven::{RavenConnectionString, RavenEtlConfiguration};
pub use reset::{ResetEtlCommand, ResetEtlOperation};
pub use transformation::Transformation;
pub use update::{UpdateEtlCommand, UpdateEtlOperation, UpdateEtlOperationResult};

#[cfg(test)]
mod fixture_tests;
