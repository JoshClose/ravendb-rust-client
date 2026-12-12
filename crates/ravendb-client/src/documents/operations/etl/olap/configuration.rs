//! Port of `Raven.Client/Documents/Operations/ETL/OLAP/OlapEtlConfiguration.cs` (with
//! `OlapEtlTable`).
//!
//! Not ported: `GetDestination` and `UsingEncryptedCommunicationChannel` (they read the
//! connection string the server attaches with `Initialize`), `ToAuditJson` and the internal
//! `Compare`.

use super::{OlapConnectionString, OlapEtlFileFormat};
use crate::documents::operations::etl::EtlType;
use crate::documents::operations::etl::configuration::etl_configuration;
use serde::{Deserialize, Serialize};

etl_configuration! {
    /// Port of `OlapEtlConfiguration`: ETL to Parquet files, partitioned by the scripts, in a
    /// folder or cloud storage.
    pub struct OlapEtlConfiguration {
        etl_type: EtlType::Olap,
        connection: OlapConnectionString,
        default_task_name: "OLAP ETL to {}",
        /// Port of `RunFrequency`: when the task runs, as a cron expression.
        pub run_frequency: Option<String> = None,
        /// Port of `Format`: the file format.
        pub format: OlapEtlFileFormat = OlapEtlFileFormat::Parquet,
        /// Port of `CustomPartitionValue`: the value of `$customPartitionValue` in scripts.
        pub custom_partition_value: Option<String> = None,
        /// Port of `OlapTables`: how documents map to table rows.
        pub olap_tables: Option<Vec<OlapEtlTable>> = None,
    }
}

impl OlapEtlConfiguration {
    fn validate_own(&self, _connection: Option<&OlapConnectionString>, _errors: &mut Vec<String>) {}
}

/// Port of `OlapEtlTable`: the column of a table that holds the source document's id.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct OlapEtlTable {
    /// Port of `TableName`.
    pub table_name: Option<String>,
    /// Port of `DocumentIdColumn`.
    pub document_id_column: Option<String>,
}

impl OlapEtlTable {
    /// The table `table_name`, whose `document_id_column` holds the source document's id.
    pub fn new(table_name: impl Into<String>, document_id_column: impl Into<String>) -> Self {
        Self {
            table_name: Some(table_name.into()),
            document_id_column: Some(document_id_column.into()),
        }
    }
}
