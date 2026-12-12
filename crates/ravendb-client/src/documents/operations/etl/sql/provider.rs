//! Port of `Raven.Client/Documents/Operations/ETL/SQL/SqlProvider.cs` and the internal
//! `SqlProviderParser.cs`.

use crate::util::macros::server_enum;

server_enum! {
    /// Port of `SqlProvider`: the database client an SQL ETL task uses.
    pub enum SqlProvider {
        /// `SqlClient`: SQL Server (`System.Data.SqlClient` or `Microsoft.Data.SqlClient`).
        SqlClient,
        /// `Npgsql`: PostgreSQL.
        Npgsql,
        /// `OleDb` (not implemented by the server).
        OleDb,
        /// `OracleClient`: Oracle (`Oracle.ManagedDataAccess.Client`).
        OracleClient,
        /// `MySqlClient`: MySQL.
        MySqlClient,
        /// `MySqlConnectorFactory`: MySQL (`MySql.Data.MySqlClient` or
        /// `MySqlConnector.MySqlConnectorFactory`).
        MySqlConnectorFactory,
    }
}

/// Why [`supported_provider`] rejected a factory name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UnsupportedFactory {
    /// C#'s `NotImplementedException`: a known factory the server doesn't support yet.
    NotImplemented,
    /// C#'s `NotSupportedException`: an unknown factory.
    NotSupported,
}

/// Port of `SqlProviderParser.GetSupportedProvider`: the provider of an ADO.NET factory name.
pub(crate) fn supported_provider(
    factory_name: Option<&str>,
) -> std::result::Result<SqlProvider, UnsupportedFactory> {
    match factory_name {
        Some("System.Data.SqlClient" | "Microsoft.Data.SqlClient") => Ok(SqlProvider::SqlClient),
        Some("Npgsql") => Ok(SqlProvider::Npgsql),
        Some(
            "System.Data.SqlServerCe.4.0" | "System.Data.OleDb" | "System.Data.SqlServerCe.3.5",
        ) => Err(UnsupportedFactory::NotImplemented),
        Some("Oracle.ManagedDataAccess.Client") => Ok(SqlProvider::OracleClient),
        Some("MySql.Data.MySqlClient" | "MySqlConnector.MySqlConnectorFactory") => {
            Ok(SqlProvider::MySqlConnectorFactory)
        }
        _ => Err(UnsupportedFactory::NotSupported),
    }
}

/// Port of `SqlConnectionStringParser.GetConnectionStringValue`: the value of the first of
/// `key_names` (ignoring case) in a `key=value;key=value` connection string.
///
/// Not ported from `SqlConnectionStringParser`: `GetDatabaseAndServerFromConnectionString`,
/// which only serves the server-side `GetDestination` and audit JSON.
pub(crate) fn connection_string_value(
    connection_string: &str,
    key_names: &[&str],
) -> Option<String> {
    for part in connection_string.split(';') {
        let mut key_value = part.splitn(2, '=');
        let key = key_value.next().unwrap_or_default().trim();
        if key_names.iter().any(|name| key.eq_ignore_ascii_case(name)) {
            // C# indexes keyValue[1] and throws when a matching part has no '='.
            return Some(key_value.next().unwrap_or_default().trim().to_owned());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_factory_names_as_csharp() {
        assert_eq!(
            supported_provider(Some("Microsoft.Data.SqlClient")),
            Ok(SqlProvider::SqlClient)
        );
        assert_eq!(
            supported_provider(Some("System.Data.SqlClient")),
            Ok(SqlProvider::SqlClient)
        );
        assert_eq!(supported_provider(Some("Npgsql")), Ok(SqlProvider::Npgsql));
        assert_eq!(
            supported_provider(Some("Oracle.ManagedDataAccess.Client")),
            Ok(SqlProvider::OracleClient)
        );
        assert_eq!(
            supported_provider(Some("MySql.Data.MySqlClient")),
            Ok(SqlProvider::MySqlConnectorFactory)
        );
        assert_eq!(
            supported_provider(Some("System.Data.OleDb")),
            Err(UnsupportedFactory::NotImplemented)
        );
        assert_eq!(
            supported_provider(Some("Sqlite")),
            Err(UnsupportedFactory::NotSupported)
        );
        assert_eq!(
            supported_provider(None),
            Err(UnsupportedFactory::NotSupported)
        );
    }

    #[test]
    fn reads_connection_string_values() {
        let cs = "Server = db1; database=Orders;Password=a=b;Flag";
        assert_eq!(
            connection_string_value(cs, &["Initial Catalog", "Database"]).as_deref(),
            Some("Orders")
        );
        assert_eq!(
            connection_string_value(cs, &["server"]).as_deref(),
            Some("db1")
        );
        assert_eq!(
            connection_string_value(cs, &["Password"]).as_deref(),
            Some("a=b")
        );
        assert_eq!(connection_string_value(cs, &["Port"]), None);
    }
}
