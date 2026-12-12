//! Port of `Raven.Client/Documents/Operations/Replication/ReplicationHubAccess.cs`,
//! `DetailedReplicationHubAccess.cs` and `ReplicationHubAccessResult.cs`.
//!
//! Not ported: the internal `ReplicationHubAccess.Validate` and
//! `DetailedReplicationHubAccess.Preferred` (server-side), and the internal
//! `ReplicationHubAccessResponse`, which no client command reads.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Port of `ReplicationHubAccess`: lets the sinks that present a certificate connect to a
/// hub, optionally limited to some document paths.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct ReplicationHubAccess {
    /// Port of `Name`: the access name sinks refer to.
    #[serde(default)]
    pub name: Option<String>,
    /// Port of `AllowedHubToSinkPaths`: what the hub sends (with filtering).
    #[serde(default)]
    pub allowed_hub_to_sink_paths: Option<Vec<String>>,
    /// Port of `AllowedSinkToHubPaths`: what the hub accepts (with filtering).
    #[serde(default)]
    pub allowed_sink_to_hub_paths: Option<Vec<String>>,
    /// Port of `CertificateBase64`: the sink's public certificate (DER, in base64).
    #[serde(default)]
    pub certificate_base64: Option<String>,
}

impl ReplicationHubAccess {
    /// An access named `name` for the certificate `certificate_base64`, with no path filters.
    pub fn new(name: impl Into<String>, certificate_base64: impl Into<String>) -> Self {
        Self {
            name: Some(name.into()),
            certificate_base64: Some(certificate_base64.into()),
            ..Self::default()
        }
    }
}

/// Port of `DetailedReplicationHubAccess`: a registered access, with its certificate's
/// details.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct DetailedReplicationHubAccess {
    /// Port of `Name`.
    #[serde(default)]
    pub name: Option<String>,
    /// Port of `Thumbprint`: the certificate's thumbprint, used to unregister the access.
    #[serde(default)]
    pub thumbprint: Option<String>,
    /// Port of `Certificate`: the public certificate, in base64.
    #[serde(default)]
    pub certificate: Option<String>,
    /// Port of `NotBefore`.
    #[serde(default, with = "crate::serde::date_time")]
    pub not_before: DateTime<Utc>,
    /// Port of `NotAfter`.
    #[serde(default, with = "crate::serde::date_time")]
    pub not_after: DateTime<Utc>,
    /// Port of `Subject`.
    #[serde(default)]
    pub subject: Option<String>,
    /// Port of `Issuer`.
    #[serde(default)]
    pub issuer: Option<String>,
    /// Port of `AllowedHubToSinkPaths`.
    #[serde(default)]
    pub allowed_hub_to_sink_paths: Option<Vec<String>>,
    /// Port of `AllowedSinkToHubPaths`.
    #[serde(default)]
    pub allowed_sink_to_hub_paths: Option<Vec<String>>,
}

/// Port of `ReplicationHubAccessResult`: a page of registered accesses.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct ReplicationHubAccessResult {
    /// Port of `Results`.
    #[serde(
        default,
        deserialize_with = "crate::http::server_node::null_as_default"
    )]
    pub results: Vec<DetailedReplicationHubAccess>,
}
