//! Port of `Raven.Client/Documents/Operations/ETL/SQL/SqlEtlConfiguration.cs` (with
//! `SqlEtlTable`).
//!
//! Not ported: `GetDestination` and `UsingEncryptedCommunicationChannel` (they read the
//! connection string the server attaches with `Initialize`), `ToAuditJson` and the internal
//! `Compare`.

use super::SqlConnectionString;
use crate::documents::operations::etl::EtlType;
use crate::documents::operations::etl::configuration::etl_configuration;
use serde::{Deserialize, Serialize};

etl_configuration! {
    /// Port of `SqlEtlConfiguration`: ETL to tables of a relational database.
    pub struct SqlEtlConfiguration {
        etl_type: EtlType::Sql,
        connection: SqlConnectionString,
        default_task_name: "SQL ETL to {}",
        /// Port of `ParameterizeDeletes`: send deletes with parameters (default `true`).
        pub parameterize_deletes: bool = true,
        /// Port of `ForceQueryRecompile`: SQL Server's `OPTION(RECOMPILE)`.
        pub force_query_recompile: bool = false,
        /// Port of `QuoteTables`: quote table names (default `true`).
        pub quote_tables: bool = true,
        /// Port of `CommandTimeout`: seconds an SQL command may take.
        pub command_timeout: Option<i32> = None,
        /// Port of `SqlTables`: the tables the scripts load to.
        #[serde(deserialize_with = "crate::http::server_node::null_as_default")]
        pub sql_tables: Vec<SqlEtlTable> = Vec::new(),
    }
}

impl SqlEtlConfiguration {
    // Port of SqlEtlConfiguration.Validate's addition.
    fn validate_own(&self, _connection: Option<&SqlConnectionString>, errors: &mut Vec<String>) {
        if self.sql_tables.is_empty() {
            errors.push("SqlTables cannot be empty".to_owned());
        }
    }
}

/// Port of `SqlEtlTable`: a table an SQL ETL task loads to.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct SqlEtlTable {
    /// Port of `TableName`.
    pub table_name: Option<String>,
    /// Port of `DocumentIdColumn`: the column holding the id of the source document.
    pub document_id_column: Option<String>,
    /// Port of `InsertOnlyMode`: insert rows without deleting the previous ones first.
    pub insert_only_mode: bool,
}

impl SqlEtlTable {
    /// The table `table_name`, whose `document_id_column` holds the source document's id.
    pub fn new(table_name: impl Into<String>, document_id_column: impl Into<String>) -> Self {
        Self {
            table_name: Some(table_name.into()),
            document_id_column: Some(document_id_column.into()),
            insert_only_mode: false,
        }
    }
}
