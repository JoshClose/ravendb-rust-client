//! Port of `Raven.Client/Documents/Operations/Configuration/ClientConfiguration.cs`.

use crate::exceptions::{Error, Result};
use crate::http::{LoadBalanceBehavior, ReadBalanceBehavior};
use serde::{Deserialize, Serialize};

/// Client settings a database administrator stores on the server, which every client applies
/// over its own conventions (C#'s `ClientConfiguration`).
///
/// The request executor fetches it when the server answers with `Refresh-Client-Configuration`
/// and applies it with [`RequestExecutor::conventions`](crate::http::RequestExecutor::conventions);
/// fields left `None` keep the client's own values, and `disabled` reverts to them.
///
/// ```
/// use ravendb_client::documents::operations::configuration::ClientConfiguration;
/// use ravendb_client::http::ReadBalanceBehavior;
///
/// let mut configuration = ClientConfiguration::default();
/// configuration.read_balance_behavior = Some(ReadBalanceBehavior::RoundRobin);
/// configuration.max_number_of_requests_per_session = Some(50);
/// configuration.set_identity_parts_separator(Some('-'))?;
/// # Ok::<(), ravendb_client::Error>(())
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct ClientConfiguration {
    /// A version identifier for the configuration.
    #[serde(default)]
    pub etag: i64,
    /// Whether the configuration is disabled (clients then use their own conventions).
    #[serde(default)]
    pub disabled: bool,
    /// Overrides `max_number_of_requests_per_session`.
    #[serde(default)]
    pub max_number_of_requests_per_session: Option<i32>,
    /// Overrides `read_balance_behavior`.
    #[serde(default)]
    pub read_balance_behavior: Option<ReadBalanceBehavior>,
    /// Overrides `load_balance_behavior`.
    #[serde(default)]
    pub load_balance_behavior: Option<LoadBalanceBehavior>,
    /// Overrides `load_balancer_context_seed`.
    #[serde(default)]
    pub load_balancer_context_seed: Option<i32>,
    #[serde(default)]
    identity_parts_separator: Option<char>,
}

impl ClientConfiguration {
    /// Port of `IdentityPartsSeparator`: overrides `identity_parts_separator`.
    pub fn identity_parts_separator(&self) -> Option<char> {
        self.identity_parts_separator
    }

    /// Sets [`identity_parts_separator`](Self::identity_parts_separator). Fails for `|`, as
    /// C#'s setter does.
    pub fn set_identity_parts_separator(&mut self, separator: Option<char>) -> Result<()> {
        if separator == Some('|') {
            return Err(Error::invalid_operation(
                "Cannot set identity parts separator to '|'.",
            ));
        }
        self.identity_parts_separator = separator;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_every_property_like_csharp() {
        let mut configuration = ClientConfiguration {
            max_number_of_requests_per_session: Some(80),
            read_balance_behavior: Some(ReadBalanceBehavior::FastestNode),
            ..ClientConfiguration::default()
        };
        configuration
            .set_identity_parts_separator(Some('-'))
            .unwrap();
        assert_eq!(
            serde_json::to_value(&configuration).unwrap(),
            serde_json::json!({
                "Etag": 0,
                "Disabled": false,
                "MaxNumberOfRequestsPerSession": 80,
                "ReadBalanceBehavior": "FastestNode",
                "LoadBalanceBehavior": null,
                "LoadBalancerContextSeed": null,
                "IdentityPartsSeparator": "-"
            })
        );
    }

    #[test]
    fn reads_server_json_and_rejects_the_pipe_separator() {
        let configuration: ClientConfiguration = serde_json::from_str(
            r#"{"Etag":5,"Disabled":true,"LoadBalanceBehavior":"UseSessionContext","LoadBalancerContextSeed":3,"New":1}"#,
        )
        .unwrap();
        assert_eq!(configuration.etag, 5);
        assert!(configuration.disabled);
        assert_eq!(
            configuration.load_balance_behavior,
            Some(LoadBalanceBehavior::UseSessionContext)
        );
        assert_eq!(configuration.identity_parts_separator(), None);
        let mut configuration = configuration;
        assert!(matches!(
            configuration.set_identity_parts_separator(Some('|')),
            Err(Error::InvalidOperation { message, .. }) if message == "Cannot set identity parts separator to '|'."
        ));
    }
}
