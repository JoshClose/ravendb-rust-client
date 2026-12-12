//! Port of `Raven.Client/Documents/Operations/ETL/Queue/RabbitMqConnectionSettings.cs`.

use crate::util::macros::debug_with_secrets;
use serde::{Deserialize, Serialize};

/// Port of `RabbitMqConnectionSettings`: how to reach a RabbitMQ broker. `Debug` hides the
/// connection string (it holds credentials).
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct RabbitMqConnectionSettings {
    /// Port of `ConnectionString`: an AMQP URI, such as `amqp://user:password@host:5672/`.
    pub connection_string: Option<String>,
}

debug_with_secrets!(RabbitMqConnectionSettings {} secrets { connection_string });

impl RabbitMqConnectionSettings {
    /// Settings with the AMQP URI `connection_string`.
    pub fn new(connection_string: impl Into<String>) -> Self {
        Self {
            connection_string: Some(connection_string.into()),
        }
    }
}
