//! Port of `Raven.Client/Documents/Operations/ETL/Snowflake/SnowflakeEtlConfiguration.cs`
//! (with `SnowflakeEtlTable`).
//!
//! Not ported: `GetDestination` and `UsingEncryptedCommunicationChannel` (server-side),
//! `ToAuditJson` and the internal `Compare`.

use super::SnowflakeConnectionString;
use crate::documents::operations::etl::EtlType;
use crate::documents::operations::etl::configuration::etl_configuration;
use serde::{Deserialize, Serialize};

etl_configuration! {
    /// Port of `SnowflakeEtlConfiguration`: ETL to Snowflake tables.
    ///
    /// ```
    /// use ravendb_client::documents::operations::etl::Transformation;
    /// use ravendb_client::documents::operations::etl::snowflake::{
    ///     SnowflakeEtlConfiguration, SnowflakeEtlTable,
    /// };
    ///
    /// let mut etl = SnowflakeEtlConfiguration::new(
    ///     "orders-to-snowflake",
    ///     "snowflake",
    ///     [Transformation::new("orders", "loadToOrders({ Total: this.Total });", ["Orders"])],
    /// );
    /// etl.snowflake_tables.push(SnowflakeEtlTable::new("Orders", "Id"));
    /// ```
    pub struct SnowflakeEtlConfiguration {
        etl_type: EtlType::Snowflake,
        connection: SnowflakeConnectionString,
        default_task_name: "Snowflake ETL to {}",
        /// Port of `CommandTimeout`: in seconds (the driver's default when `None`).
        pub command_timeout: Option<i32> = None,
        /// Port of `SnowflakeTables`: the tables the scripts load to. At least one is needed.
        #[serde(deserialize_with = "crate::http::server_node::null_as_default")]
        pub snowflake_tables: Vec<SnowflakeEtlTable> = Vec::new(),
    }
}

impl SnowflakeEtlConfiguration {
    // Port of SnowflakeEtlConfiguration.Validate's addition.
    fn validate_own(
        &self,
        _connection: Option<&SnowflakeConnectionString>,
        errors: &mut Vec<String>,
    ) {
        if self.snowflake_tables.is_empty() {
            errors.push("SnowflakeTables cannot be empty".to_owned());
        }
    }
}

/// Port of `SnowflakeEtlTable`: a table a Snowflake ETL task loads to.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct SnowflakeEtlTable {
    /// Port of `TableName`.
    pub table_name: Option<String>,
    /// Port of `DocumentIdColumn`: the column holding the source document's id.
    pub document_id_column: Option<String>,
    /// Port of `InsertOnlyMode`: only insert rows, never delete the previous ones first.
    pub insert_only_mode: bool,
}

impl SnowflakeEtlTable {
    /// The table `table_name`, with the document id in `document_id_column`.
    pub fn new(table_name: impl Into<String>, document_id_column: impl Into<String>) -> Self {
        Self {
            table_name: Some(table_name.into()),
            document_id_column: Some(document_id_column.into()),
            insert_only_mode: false,
        }
    }
}
