//! Port of `Raven.Client.Documents.Operations.ETL.Queue`: queue ETL (Kafka, RabbitMQ, Azure
//! Queue Storage) and queue connection strings.

mod broker_type;

pub use broker_type::QueueBrokerType;
