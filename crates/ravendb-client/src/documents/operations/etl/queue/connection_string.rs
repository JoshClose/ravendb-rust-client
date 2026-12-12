//! Port of `Raven.Client/Documents/Operations/ETL/Queue/QueueConnectionString.cs`.
//!
//! Not ported: the internal `GetUrl`, `IsEqual` and `ToAuditJson` (server-side).

use super::{
    AmazonSqsConnectionSettings, AzureQueueStorageConnectionSettings,
    AzureServiceBusConnectionSettings, KafkaConnectionSettings, QueueBrokerType,
    RabbitMqConnectionSettings,
};
use crate::documents::operations::connection_strings::{
    ConnectionString, ConnectionStringType, UsedBy,
};
use crate::exceptions::{Error, Result};
use serde::{Deserialize, Serialize};

/// Port of `QueueConnectionString`: a message broker (Kafka, RabbitMQ, Azure Queue Storage,
/// Amazon SQS or Azure Service Bus), with the settings of its type. The settings types hide their secrets in `Debug`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct QueueConnectionString {
    /// Port of `BrokerType`.
    pub broker_type: QueueBrokerType,
    /// Port of `KafkaConnectionSettings`.
    pub kafka_connection_settings: Option<KafkaConnectionSettings>,
    /// Port of `RabbitMqConnectionSettings`.
    pub rabbit_mq_connection_settings: Option<RabbitMqConnectionSettings>,
    /// Port of `AzureQueueStorageConnectionSettings`.
    pub azure_queue_storage_connection_settings: Option<AzureQueueStorageConnectionSettings>,
    /// Port of `AmazonSqsConnectionSettings`.
    pub amazon_sqs_connection_settings: Option<AmazonSqsConnectionSettings>,
    /// Port of `AzureServiceBusConnectionSettings`.
    pub azure_service_bus_connection_settings: Option<AzureServiceBusConnectionSettings>,
    /// C#'s computed `Type`, written but never read.
    #[serde(rename = "Type", skip_deserializing)]
    connection_string_type: ConnectionStringType,
    /// Port of `Name`.
    pub name: Option<String>,
    /// C#'s internal `UsedBy`, always written empty.
    #[serde(skip_deserializing)]
    used_by: UsedBy,
}

impl Default for QueueConnectionString {
    fn default() -> Self {
        Self {
            broker_type: QueueBrokerType::None,
            kafka_connection_settings: None,
            rabbit_mq_connection_settings: None,
            azure_queue_storage_connection_settings: None,
            amazon_sqs_connection_settings: None,
            azure_service_bus_connection_settings: None,
            connection_string_type: ConnectionStringType::Queue,
            name: None,
            used_by: UsedBy,
        }
    }
}

impl QueueConnectionString {
    /// A Kafka connection string named `name`.
    pub fn kafka(name: impl Into<String>, settings: KafkaConnectionSettings) -> Self {
        Self {
            name: Some(name.into()),
            broker_type: QueueBrokerType::Kafka,
            kafka_connection_settings: Some(settings),
            ..Self::default()
        }
    }

    /// A RabbitMQ connection string named `name`.
    pub fn rabbit_mq(name: impl Into<String>, settings: RabbitMqConnectionSettings) -> Self {
        Self {
            name: Some(name.into()),
            broker_type: QueueBrokerType::RabbitMq,
            rabbit_mq_connection_settings: Some(settings),
            ..Self::default()
        }
    }

    /// An Azure Queue Storage connection string named `name`.
    pub fn azure_queue_storage(
        name: impl Into<String>,
        settings: AzureQueueStorageConnectionSettings,
    ) -> Self {
        Self {
            name: Some(name.into()),
            broker_type: QueueBrokerType::AzureQueueStorage,
            azure_queue_storage_connection_settings: Some(settings),
            ..Self::default()
        }
    }

    /// An Amazon SQS connection string named `name`.
    pub fn amazon_sqs(name: impl Into<String>, settings: AmazonSqsConnectionSettings) -> Self {
        Self {
            name: Some(name.into()),
            broker_type: QueueBrokerType::AmazonSqs,
            amazon_sqs_connection_settings: Some(settings),
            ..Self::default()
        }
    }

    /// An Azure Service Bus connection string named `name`.
    pub fn azure_service_bus(
        name: impl Into<String>,
        settings: AzureServiceBusConnectionSettings,
    ) -> Self {
        Self {
            name: Some(name.into()),
            broker_type: QueueBrokerType::AzureServiceBus,
            azure_service_bus_connection_settings: Some(settings),
            ..Self::default()
        }
    }
}

impl ConnectionString for QueueConnectionString {
    fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    fn connection_string_type(&self) -> ConnectionStringType {
        ConnectionStringType::Queue
    }

    fn validate_impl(&mut self, errors: &mut Vec<String>) -> Result<()> {
        let blank = |value: Option<&String>| value.is_none_or(|v| v.trim().is_empty());
        match self.broker_type {
            QueueBrokerType::Kafka => {
                let settings = self.kafka_connection_settings.as_ref();
                if blank(settings.and_then(|s| s.bootstrap_servers.as_ref())) {
                    errors.push("KafkaConnectionSettings has no valid setting.".to_owned());
                }
            }
            QueueBrokerType::RabbitMq => {
                let settings = self.rabbit_mq_connection_settings.as_ref();
                if blank(settings.and_then(|s| s.connection_string.as_ref())) {
                    errors.push("RabbitMqConnectionSettings has no valid setting.".to_owned());
                }
            }
            QueueBrokerType::AzureQueueStorage => {
                // C# throws a NullReferenceException when the settings are missing.
                if !self
                    .azure_queue_storage_connection_settings
                    .as_ref()
                    .is_some_and(AzureQueueStorageConnectionSettings::is_valid_connection)
                {
                    errors.push(
                        "AzureQueueStorageConnectionSettings has no valid setting.".to_owned(),
                    );
                }
            }
            QueueBrokerType::AmazonSqs => {
                // C# throws a NullReferenceException when the settings are missing.
                if !self
                    .amazon_sqs_connection_settings
                    .as_ref()
                    .is_some_and(AmazonSqsConnectionSettings::is_valid_connection)
                {
                    errors.push("AmazonSqsConnectionSettings has no valid setting.".to_owned());
                }
            }
            QueueBrokerType::AzureServiceBus => {
                if !self
                    .azure_service_bus_connection_settings
                    .as_ref()
                    .is_some_and(AzureServiceBusConnectionSettings::is_valid_connection)
                {
                    errors
                        .push("AzureServiceBusConnectionSettings has no valid setting.".to_owned());
                }
            }
            ref other => {
                return Err(Error::not_supported(format!(
                    "'{other}' broker is not supported"
                )));
            }
        }
        Ok(())
    }
}
