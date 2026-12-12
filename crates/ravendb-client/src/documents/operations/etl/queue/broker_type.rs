//! Port of `Raven.Client/Documents/Operations/ETL/Queue/QueueBrokerType.cs`.

use crate::util::macros::server_enum;

server_enum! {
    /// Port of `QueueBrokerType`: the message broker of a queue ETL task, queue sink or queue
    /// connection string.
    pub enum QueueBrokerType {
        /// `None`.
        None,
        /// `Kafka`.
        Kafka,
        /// `RabbitMq`.
        RabbitMq,
        /// `AzureQueueStorage`.
        AzureQueueStorage,
        /// `AmazonSqs`.
        AmazonSqs,
        /// `AzureServiceBus`.
        AzureServiceBus,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_the_csharp_names() {
        for (value, name) in [
            (QueueBrokerType::None, "None"),
            (QueueBrokerType::Kafka, "Kafka"),
            (QueueBrokerType::RabbitMq, "RabbitMq"),
            (QueueBrokerType::AzureQueueStorage, "AzureQueueStorage"),
            (QueueBrokerType::AmazonSqs, "AmazonSqs"),
            (QueueBrokerType::AzureServiceBus, "AzureServiceBus"),
        ] {
            let json = serde_json::to_string(&value).unwrap();
            assert_eq!(json, format!("\"{name}\""));
            assert_eq!(
                serde_json::from_str::<QueueBrokerType>(&json).unwrap(),
                value
            );
        }
        assert_eq!(
            serde_json::from_str::<QueueBrokerType>("\"FutureBroker\"").unwrap(),
            QueueBrokerType::Unknown("FutureBroker".into())
        );
    }
}
