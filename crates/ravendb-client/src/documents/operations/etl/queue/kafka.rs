//! Port of `Raven.Client/Documents/Operations/ETL/Queue/KafkaConnectionSettings.cs`.

use crate::util::macros::debug_with_secrets;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Port of `KafkaConnectionSettings`: how to reach a Kafka cluster. `Debug` shows the
/// option names but not their values (they hold passwords).
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct KafkaConnectionSettings {
    /// Port of `BootstrapServers`: `host:port` pairs, separated by commas.
    pub bootstrap_servers: Option<String>,
    /// Port of `ConnectionOptions`: Kafka client options, such as `security.protocol`.
    pub connection_options: Option<HashMap<String, String>>,
    /// Port of `UseRavenCertificate`: authenticate with the server's certificate.
    pub use_raven_certificate: bool,
}

debug_with_secrets!(KafkaConnectionSettings {
    bootstrap_servers,
    use_raven_certificate,
} secrets {
    connection_options,
});

impl KafkaConnectionSettings {
    /// Settings for the cluster at `bootstrap_servers`.
    pub fn new(bootstrap_servers: impl Into<String>) -> Self {
        Self {
            bootstrap_servers: Some(bootstrap_servers.into()),
            ..Self::default()
        }
    }
}
