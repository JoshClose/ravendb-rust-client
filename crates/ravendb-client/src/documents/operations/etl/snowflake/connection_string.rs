//! Port of `Raven.Client/Documents/Operations/ETL/Snowflake/SnowflakeConnectionString.cs`.
//!
//! Not ported: `IsEqual`, `ToAuditJson` and the internal `GetDestination` (server-side).

use crate::documents::operations::connection_strings::{
    ConnectionString, ConnectionStringType, UsedBy,
};
use crate::exceptions::Result;
use crate::util::macros::debug_with_secrets;
use serde::{Deserialize, Serialize};

/// Port of `SnowflakeConnectionString`: a Snowflake account, database and schema, as an ADO.NET
/// style connection string (`account=…;user=…;password=…;db=…;schema=…;warehouse=…`). `Debug`
/// hides the connection string.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct SnowflakeConnectionString {
    /// Port of `ConnectionString`.
    pub connection_string: Option<String>,
    /// C#'s computed `Type`, written but never read.
    #[serde(rename = "Type", skip_deserializing)]
    connection_string_type: ConnectionStringType,
    /// Port of `Name`.
    pub name: Option<String>,
    /// C#'s internal `UsedBy`, always written empty.
    #[serde(skip_deserializing)]
    used_by: UsedBy,
}

debug_with_secrets!(SnowflakeConnectionString {
    connection_string_type,
    name,
    used_by,
} secrets {
    connection_string,
});

impl Default for SnowflakeConnectionString {
    fn default() -> Self {
        Self {
            connection_string: None,
            connection_string_type: ConnectionStringType::Snowflake,
            name: None,
            used_by: UsedBy,
        }
    }
}

impl SnowflakeConnectionString {
    /// A connection string named `name`.
    pub fn new(name: impl Into<String>, connection_string: impl Into<String>) -> Self {
        Self {
            name: Some(name.into()),
            connection_string: Some(connection_string.into()),
            ..Self::default()
        }
    }
}

impl ConnectionString for SnowflakeConnectionString {
    fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    fn connection_string_type(&self) -> ConnectionStringType {
        ConnectionStringType::Snowflake
    }

    fn validate_impl(&mut self, errors: &mut Vec<String>) -> Result<()> {
        if self.connection_string.as_deref().is_none_or(str::is_empty) {
            errors.push("ConnectionString cannot be empty".to_owned());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_and_hides_the_connection_string() {
        let mut cs = SnowflakeConnectionString::new("sf", "account=a;password=very-secret");
        let mut errors = Vec::new();
        assert!(cs.validate(&mut errors).unwrap());
        assert!(!format!("{cs:?}").contains("very-secret"));

        let mut empty = SnowflakeConnectionString::default();
        assert!(!empty.validate(&mut errors).unwrap());
        assert_eq!(errors, ["ConnectionString cannot be empty"]);
    }
}
