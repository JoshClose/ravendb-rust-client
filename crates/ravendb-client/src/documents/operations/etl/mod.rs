//! Port of `Raven.Client.Documents.Operations.ETL`: ETL configurations and transformation
//! scripts for every target of 6.2 (RavenDB, SQL, OLAP, Elasticsearch, and queues: Kafka,
//! RabbitMQ, Azure Queue Storage), and the operations that add, update and reset ETL tasks.
//!
//! Each target has its configuration type and connection string type:
//!
//! | Target | Configuration | Connection string |
//! |---|---|---|
//! | RavenDB | [`RavenEtlConfiguration`] | [`RavenConnectionString`] |
//! | SQL | [`sql::SqlEtlConfiguration`] | [`sql::SqlConnectionString`] |
//! | OLAP | [`olap::OlapEtlConfiguration`] | [`olap::OlapConnectionString`] |
//! | Elasticsearch | [`elastic_search::ElasticSearchEtlConfiguration`] | [`elastic_search::ElasticSearchConnectionString`] |
//! | Kafka, RabbitMQ, Azure Queue Storage | [`queue::QueueEtlConfiguration`] | [`queue::QueueConnectionString`] |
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
