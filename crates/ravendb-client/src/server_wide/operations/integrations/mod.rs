//! Port of `Raven.Client.ServerWide.Operations.Integrations`:
//! `IntegrationConfigurations.cs` and the PostgreSQL configuration types (the operation that
//! sets them is
//! [`ConfigurePostgreSqlOperation`](crate::documents::operations::integrations::postgresql::ConfigurePostgreSqlOperation)).

pub mod postgresql;

use serde::{Deserialize, Serialize};

/// Port of `IntegrationConfigurations`: the integrations of a database.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct IntegrationConfigurations {
    /// Port of `PostgreSql`: the PostgreSQL protocol integration.
    #[serde(default)]
    pub postgre_sql: Option<postgresql::PostgreSqlConfiguration>,
}
