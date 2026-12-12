//! Port of `Raven.Client/Documents/Operations/QueueSink/QueueSinkConfiguration.cs` and
//! `QueueSinkScript.cs`.
//!
//! The add and update commands send a configuration through C#'s default serializer (not
//! `ToJson`), so the Rust fields follow the declaration order and include `TestMode`. The
//! database record stores what `ToJson` writes (without `TestMode`, and scripts without
//! `Disabled`); reading accepts both.

use crate::documents::operations::etl::queue::QueueBrokerType;
use serde::{Deserialize, Serialize};

/// Port of `QueueSinkConfiguration`: a queue sink task.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct QueueSinkConfiguration {
    /// Port of `BrokerType`: must match the connection string's broker.
    #[serde(default)]
    pub broker_type: QueueBrokerType,
    /// Port of `TaskId`: 0 for a new task.
    #[serde(default)]
    pub task_id: i64,
    /// Port of `Disabled`.
    #[serde(default)]
    pub disabled: bool,
    /// Port of `Name`: the task name. Required.
    #[serde(default)]
    pub name: Option<String>,
    /// Port of `MentorNode`.
    #[serde(default)]
    pub mentor_node: Option<String>,
    /// Port of `PinToMentorNode`.
    #[serde(default)]
    pub pin_to_mentor_node: bool,
    /// Port of `ConnectionStringName`: the queue connection string to read from.
    #[serde(default)]
    pub connection_string_name: Option<String>,
    /// Port of the internal `TestMode`, which C#'s serializer still writes (always `false`
    /// from a client).
    #[serde(default)]
    test_mode: bool,
    /// Port of `Scripts`: one per set of queues. At least one is required.
    #[serde(
        default,
        deserialize_with = "crate::http::server_node::null_as_default"
    )]
    pub scripts: Vec<QueueSinkScript>,
}

impl QueueSinkConfiguration {
    /// A queue sink named `name` reading through the connection string
    /// `connection_string_name` from a `broker_type` broker, without scripts yet.
    pub fn new(
        name: impl Into<String>,
        connection_string_name: impl Into<String>,
        broker_type: QueueBrokerType,
    ) -> Self {
        Self {
            name: Some(name.into()),
            connection_string_name: Some(connection_string_name.into()),
            broker_type,
            ..Self::default()
        }
    }

    /// Port of `GetDefaultTaskName`: the name the server gives a task without one.
    pub fn default_task_name(&self) -> String {
        format!(
            "Queue Sink to {}",
            self.connection_string_name.as_deref().unwrap_or_default()
        )
    }
}

/// Port of `QueueSinkScript`: a script run for each message read from its queues.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct QueueSinkScript {
    /// Port of `Name`: unique within the task (case-insensitive).
    #[serde(default)]
    pub name: Option<String>,
    /// Port of `Queues`: the queues (Kafka topics) the script reads.
    #[serde(
        default,
        deserialize_with = "crate::http::server_node::null_as_default"
    )]
    pub queues: Vec<String>,
    /// Port of `Script`: JavaScript run with each message as `this`; `put(id, doc)` stores a
    /// document.
    #[serde(default)]
    pub script: Option<String>,
    /// Port of `Disabled`.
    #[serde(default)]
    pub disabled: bool,
}

impl QueueSinkScript {
    /// A script named `name` that runs `script` for each message of `queues`.
    pub fn new(
        name: impl Into<String>,
        queues: impl IntoIterator<Item = impl Into<String>>,
        script: impl Into<String>,
    ) -> Self {
        Self {
            name: Some(name.into()),
            queues: queues.into_iter().map(Into::into).collect(),
            script: Some(script.into()),
            disabled: false,
        }
    }
}
