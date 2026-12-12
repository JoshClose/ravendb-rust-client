//! Port of `Raven.Client/Documents/Operations/ETL/SQL/SqlConnectionString.cs`.
//!
//! Not ported: `IsEqual` and `ToAuditJson` (server-side).

use super::provider::{UnsupportedFactory, supported_provider};
use crate::documents::operations::connection_strings::{
    ConnectionString, ConnectionStringType, UsedBy,
};
use crate::exceptions::Result;
use crate::util::macros::debug_with_secrets;
use serde::{Deserialize, Serialize};

/// Port of `SqlConnectionString`: a relational database, reached with an ADO.NET connection
/// string and factory name. The connection string holds credentials, so `Debug` hides it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct SqlConnectionString {
    /// Port of `ConnectionString`: the ADO.NET connection string.
    pub connection_string: Option<String>,
    /// Port of `FactoryName`: the ADO.NET provider, for example `Microsoft.Data.SqlClient`,
    /// `Npgsql`, `MySqlConnector.MySqlConnectorFactory` or `Oracle.ManagedDataAccess.Client`.
    pub factory_name: Option<String>,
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

debug_with_secrets!(SqlConnectionString { factory_name, connection_string_type, name, used_by } secrets { connection_string });

impl Default for SqlConnectionString {
    fn default() -> Self {
        Self {
            connection_string: None,
            factory_name: None,
            connection_string_type: ConnectionStringType::Sql,
            name: None,
            used_by: UsedBy,
        }
    }
}

impl SqlConnectionString {
    /// A connection string named `name`: `connection_string` used with the ADO.NET provider
    /// `factory_name`.
    pub fn new(
        name: impl Into<String>,
        connection_string: impl Into<String>,
        factory_name: impl Into<String>,
    ) -> Self {
        Self {
            name: Some(name.into()),
            connection_string: Some(connection_string.into()),
            factory_name: Some(factory_name.into()),
            ..Self::default()
        }
    }
}

impl ConnectionString for SqlConnectionString {
    fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    fn connection_string_type(&self) -> ConnectionStringType {
        ConnectionStringType::Sql
    }

    fn validate_impl(&mut self, errors: &mut Vec<String>) -> Result<()> {
        let factory = self.factory_name.as_deref().unwrap_or_default();
        match supported_provider(self.factory_name.as_deref()) {
            Ok(_) => {}
            Err(UnsupportedFactory::NotImplemented) => {
                errors.push(format!("Factory '{factory}' is not implemented yet."));
            }
            Err(UnsupportedFactory::NotSupported) => {
                errors.push(format!("Unsupported factory '{factory}'"));
            }
        }
        if self.connection_string.as_deref().is_none_or(str::is_empty) {
            errors.push("ConnectionString cannot be empty".to_owned());
        }
        Ok(())
    }
}
