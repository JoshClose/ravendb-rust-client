//! Port of `Raven.Client/Documents/Operations/ETL/RavenEtlConfiguration.cs` and
//! `RavenConnectionString.cs`: ETL to another RavenDB database.
//!
//! Not ported: `GetDestination` and `UsingEncryptedCommunicationChannel` (they read the
//! connection string the server attaches with `Initialize`), `IsEqual`, `ToAuditJson` and the
//! internal `Compare`.

use super::EtlType;
use super::configuration::etl_configuration;
use crate::documents::operations::connection_strings::{
    ConnectionString, ConnectionStringType, UsedBy,
};
use crate::exceptions::Result;
use serde::{Deserialize, Serialize};

/// Port of `RavenConnectionString`: a RavenDB database, found through the cluster at
/// `topology_discovery_urls`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct RavenConnectionString {
    /// Port of `TopologyDiscoveryUrls`: URLs of nodes of the destination cluster.
    pub topology_discovery_urls: Option<Vec<String>>,
    /// Port of `Database`: the destination database.
    pub database: Option<String>,
    /// C#'s computed `Type`, written but never read.
    #[serde(skip_deserializing)]
    #[serde(rename = "Type")]
    connection_string_type: ConnectionStringType,
    /// Port of `Name`.
    pub name: Option<String>,
    /// C#'s internal `UsedBy`, always written empty.
    #[serde(skip_deserializing)]
    used_by: UsedBy,
}

impl Default for RavenConnectionString {
    fn default() -> Self {
        Self {
            topology_discovery_urls: None,
            database: None,
            connection_string_type: ConnectionStringType::Raven,
            name: None,
            used_by: UsedBy,
        }
    }
}

impl RavenConnectionString {
    /// A connection string named `name` to `database`, found through the cluster at `urls`.
    pub fn new<I, S>(name: impl Into<String>, database: impl Into<String>, urls: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            name: Some(name.into()),
            database: Some(database.into()),
            topology_discovery_urls: Some(urls.into_iter().map(Into::into).collect()),
            ..Self::default()
        }
    }
}

impl ConnectionString for RavenConnectionString {
    fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    fn connection_string_type(&self) -> ConnectionStringType {
        ConnectionStringType::Raven
    }

    fn validate_impl(&mut self, errors: &mut Vec<String>) -> Result<()> {
        if self.database.as_deref().is_none_or(str::is_empty) {
            errors.push("Database cannot be empty".to_owned());
        }
        match &mut self.topology_discovery_urls {
            None => errors.push("TopologyDiscoveryUrls cannot be empty".to_owned()),
            Some(urls) => {
                if urls.is_empty() {
                    errors.push("TopologyDiscoveryUrls cannot be empty".to_owned());
                }
                for url in urls.iter_mut() {
                    *url = url.trim().to_owned();
                }
            }
        }
        Ok(())
    }
}

etl_configuration! {
    /// Port of `RavenEtlConfiguration`: ETL to another RavenDB database.
    ///
    /// ```
    /// use ravendb_client::documents::operations::etl::{RavenEtlConfiguration, Transformation};
    ///
    /// let etl = RavenEtlConfiguration::new(
    ///     "users-to-reporting",
    ///     "to-reporting",
    ///     [Transformation::new("users", "loadToUsers(this);", ["Users"])],
    /// );
    /// assert_eq!(etl.transforms.len(), 1);
    /// ```
    pub struct RavenEtlConfiguration {
        etl_type: EtlType::Raven,
        connection: RavenConnectionString,
        default_task_name: "RavenDB ETL to {}",
        /// Port of `LoadRequestTimeoutInSec`: how long a batch sent to the destination may
        /// take.
        pub load_request_timeout_in_sec: Option<i32> = None,
        /// Port of `SkipOverwriteIfUnchanged`: keep a destination document as it is when the
        /// transformed result equals what it already stores, so its etag doesn't change and
        /// nothing downstream (indexes, subscriptions, revisions, replication, ETL) runs.
        ///
        /// Applies only to scripts that load into the source document's collection (or tasks
        /// without a script): loads into other collections, and scripts that add attachments,
        /// counters or time series, always rewrite the document. Changes to `@collection`,
        /// `@expires`, `@refresh`, `@archive-at` and `@archived` are still written; changes to
        /// other `@` metadata alone are not.
        pub skip_overwrite_if_unchanged: bool = false,
    }
}

impl RavenEtlConfiguration {
    fn validate_own(&self, _connection: Option<&RavenConnectionString>, _errors: &mut Vec<String>) {
    }
}
