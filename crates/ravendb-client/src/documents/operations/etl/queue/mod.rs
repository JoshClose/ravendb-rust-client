//! Port of `Raven.Client.Documents.Operations.ETL.Queue`: ETL to message brokers (Kafka,
//! RabbitMQ and Azure Queue Storage).

mod azure_queue_storage;
mod broker_type;
mod configuration;
mod connection_string;
mod kafka;
mod rabbitmq;

pub use azure_queue_storage::{AzureQueueStorageConnectionSettings, EntraId, Passwordless};
pub use broker_type::QueueBrokerType;
pub use configuration::{EtlQueue, QueueEtlConfiguration};
pub use connection_string::QueueConnectionString;
pub use kafka::KafkaConnectionSettings;
pub use rabbitmq::RabbitMqConnectionSettings;
