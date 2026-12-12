//! Port of `Raven.Client/Documents/Operations/ETL/Elasticsearch/ElasticsearchConnectionString.cs`
//! (`ElasticSearchConnectionString`, `Authentication`, `ApiKeyAuthentication`,
//! `BasicAuthentication` and `CertificateAuthentication`).
//!
//! Not ported: `IsEqual` and `ToAuditJson` (server-side).

use crate::documents::operations::connection_strings::{
    ConnectionString, ConnectionStringType, UsedBy,
};
use crate::exceptions::Result;
use crate::util::macros::debug_with_secrets;
use serde::{Deserialize, Serialize};
use std::fmt;

/// Port of `ElasticSearchConnectionString`: an Elasticsearch cluster.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct ElasticSearchConnectionString {
    /// Port of `Nodes`: URLs of nodes of the cluster.
    pub nodes: Option<Vec<String>>,
    /// Port of `Authentication`: how the server authenticates (none when `None`).
    pub authentication: Option<Authentication>,
    /// C#'s computed `Type`, written but never read.
    #[serde(rename = "Type", skip_deserializing)]
    connection_string_type: ConnectionStringType,
    /// Port of the obsolete `EnableCompatibilityMode`: Elasticsearch 8 no longer needs it.
    pub enable_compatibility_mode: bool,
    /// Port of `Name`.
    pub name: Option<String>,
    /// C#'s internal `UsedBy`, always written empty.
    #[serde(skip_deserializing)]
    used_by: UsedBy,
}

impl Default for ElasticSearchConnectionString {
    fn default() -> Self {
        Self {
            nodes: None,
            authentication: None,
            connection_string_type: ConnectionStringType::ElasticSearch,
            enable_compatibility_mode: false,
            name: None,
            used_by: UsedBy,
        }
    }
}

impl ElasticSearchConnectionString {
    /// A connection string named `name` to the cluster at `nodes`, without authentication.
    pub fn new<I, S>(name: impl Into<String>, nodes: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            name: Some(name.into()),
            nodes: Some(nodes.into_iter().map(Into::into).collect()),
            ..Self::default()
        }
    }
}

impl ConnectionString for ElasticSearchConnectionString {
    fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    fn connection_string_type(&self) -> ConnectionStringType {
        ConnectionStringType::ElasticSearch
    }

    fn validate_impl(&mut self, errors: &mut Vec<String>) -> Result<()> {
        match &mut self.nodes {
            None => errors.push("Nodes cannot be empty".to_owned()),
            Some(nodes) => {
                if nodes.is_empty() {
                    errors.push("Nodes cannot be empty".to_owned());
                }
                for node in nodes.iter_mut() {
                    *node = node.trim().to_owned();
                }
            }
        }
        Ok(())
    }
}

/// Port of `Authentication`: how the server authenticates to Elasticsearch.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct Authentication {
    /// Port of `ApiKey`.
    pub api_key: Option<ApiKeyAuthentication>,
    /// Port of `Basic`: user name and password.
    pub basic: Option<BasicAuthentication>,
    /// Port of `Certificate`: client certificates.
    pub certificate: Option<CertificateAuthentication>,
}

/// Port of `ApiKeyAuthentication`: an API key, as an id and key or encoded. `Debug` hides
/// the keys.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct ApiKeyAuthentication {
    /// Port of `ApiKeyId`.
    pub api_key_id: Option<String>,
    /// Port of `ApiKey`.
    pub api_key: Option<String>,
    /// Port of `EncodedApiKey`: the id and key, base64-encoded.
    pub encoded_api_key: Option<String>,
}

debug_with_secrets!(ApiKeyAuthentication { api_key_id } secrets { api_key, encoded_api_key });

impl ApiKeyAuthentication {
    /// An API key given as its id and key.
    pub fn new(api_key_id: impl Into<String>, api_key: impl Into<String>) -> Self {
        Self {
            api_key_id: Some(api_key_id.into()),
            api_key: Some(api_key.into()),
            encoded_api_key: None,
        }
    }

    /// An API key given encoded (`base64(id:key)`).
    pub fn encoded(encoded_api_key: impl Into<String>) -> Self {
        Self {
            encoded_api_key: Some(encoded_api_key.into()),
            ..Self::default()
        }
    }
}

/// Port of `BasicAuthentication`: a user name and password. `Debug` hides the password.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct BasicAuthentication {
    /// Port of `Username`.
    pub username: Option<String>,
    /// Port of `Password`.
    pub password: Option<String>,
}

debug_with_secrets!(BasicAuthentication { username } secrets { password });

impl BasicAuthentication {
    /// A user name and password.
    pub fn new(username: impl Into<String>, password: impl Into<String>) -> Self {
        Self {
            username: Some(username.into()),
            password: Some(password.into()),
        }
    }
}

/// Port of `CertificateAuthentication`: client certificates, base64-encoded. `Debug` shows
/// only how many there are.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct CertificateAuthentication {
    /// Port of `CertificatesBase64`.
    pub certificates_base64: Option<Vec<String>>,
}

impl CertificateAuthentication {
    /// Client certificates, base64-encoded.
    pub fn new<I, S>(certificates_base64: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            certificates_base64: Some(certificates_base64.into_iter().map(Into::into).collect()),
        }
    }
}

impl fmt::Debug for CertificateAuthentication {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        struct Count(usize);
        impl fmt::Debug for Count {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "[*** x{}]", self.0)
            }
        }
        f.debug_struct("CertificateAuthentication")
            .field(
                "certificates_base64",
                &self.certificates_base64.as_ref().map(|c| Count(c.len())),
            )
            .finish()
    }
}
