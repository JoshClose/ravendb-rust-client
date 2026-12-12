//! Port of `Raven.Client.Documents.Operations.QueueSink`: queue sinks, which read messages from
//! Kafka, RabbitMQ or Azure Service Bus and run a script that stores documents.
//!
//! C#'s `AddQueueSinkOperation<T>` and `UpdateQueueSinkOperation<T>` take a connection
//! string type they never use; the Rust operations drop it.
//!
//! Not ported (server-side): `QueueSinkConfiguration.Initialize`, `Validate`,
//! `GetDestination` and `Compare`, `QueueSinkScript.Compare`, and the internal
//! `QueueSinkConfigurationCompareDifferences` flags those return.

mod add;
mod azure_service_bus_sink_source;
mod configuration;
mod process_state;
mod update;

pub use add::{AddQueueSinkCommand, AddQueueSinkOperation, AddQueueSinkOperationResult};
pub use azure_service_bus_sink_source::AzureServiceBusSinkSource;
pub use configuration::{QueueSinkConfiguration, QueueSinkScript};
pub use process_state::QueueSinkProcessState;
pub use update::{
    UpdateQueueSinkCommand, UpdateQueueSinkOperation, UpdateQueueSinkOperationResult,
};

#[cfg(test)]
mod fixture_tests;
