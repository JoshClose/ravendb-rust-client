//! Port of `Raven.Client/Documents/Operations/ETL/Queue/QueueEtlConfiguration.cs` (with
//! `EtlQueue`).
//!
//! Not ported: `GetDestination` and `UsingEncryptedCommunicationChannel` (they read the
//! connection string the server attaches with `Initialize`), `ToAuditJson` and the internal
//! `Compare`.

use super::{QueueBrokerType, QueueConnectionString};
use crate::documents::operations::etl::EtlType;
use crate::documents::operations::etl::configuration::etl_configuration;
use serde::{Deserialize, Serialize};

etl_configuration! {
    /// Port of `QueueEtlConfiguration`: ETL to Kafka, RabbitMQ or Azure Queue Storage.
    pub struct QueueEtlConfiguration {
        etl_type: EtlType::Queue,
        connection: QueueConnectionString,
        default_task_name: "Queue ETL to {}",
        /// Port of `Queues`: options of the queues the scripts load to.
        #[serde(deserialize_with = "crate::http::server_node::null_as_default")]
        pub queues: Vec<EtlQueue> = Vec::new(),
        /// Port of `BrokerType`: must match the connection string's.
        pub broker_type: QueueBrokerType = QueueBrokerType::None,
        /// Port of `SkipAutomaticQueueDeclaration`: don't create the queues (RabbitMQ).
        pub skip_automatic_queue_declaration: bool = false,
    }
}

impl QueueEtlConfiguration {
    // Port of QueueEtlConfiguration.Validate's addition.
    fn validate_own(&self, connection: Option<&QueueConnectionString>, errors: &mut Vec<String>) {
        if connection.is_some_and(|c| c.broker_type != self.broker_type) {
            errors.push(
                "Broker type must be the same in the ETL configuration and in Connection string."
                    .to_owned(),
            );
        }
    }
}

/// Port of `EtlQueue`: options of a queue a queue ETL task loads to.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct EtlQueue {
    /// Port of `Name`.
    pub name: Option<String>,
    /// Port of `DeleteProcessedDocuments`: delete documents once they are sent.
    pub delete_processed_documents: bool,
}

impl EtlQueue {
    /// Options of the queue `name`.
    pub fn new(name: impl Into<String>, delete_processed_documents: bool) -> Self {
        Self {
            name: Some(name.into()),
            delete_processed_documents,
        }
    }
}
