//! Port of `Raven.Client.Documents.Operations.ETL.Queue`: ETL to message brokers (Kafka,
//! RabbitMQ, Azure Queue Storage, Amazon SQS and Azure Service Bus).

mod amazon_sqs;
mod azure_queue_storage;
mod azure_service_bus;
mod broker_type;
mod configuration;
mod connection_string;
mod kafka;
mod rabbitmq;

pub use amazon_sqs::{AmazonSqsConnectionSettings, AmazonSqsCredentials};
pub use azure_queue_storage::{AzureQueueStorageConnectionSettings, EntraId, Passwordless};
pub use azure_service_bus::{
    AzureServiceBusConnectionSettings, AzureServiceBusEntraId, AzureServiceBusPasswordless,
};
pub use broker_type::QueueBrokerType;
pub use configuration::{EtlQueue, QueueEtlConfiguration};
pub use connection_string::QueueConnectionString;
pub use kafka::KafkaConnectionSettings;
pub use rabbitmq::RabbitMqConnectionSettings;
