//! The CDC sink configuration and a SQL connection string as C#'s `ToJson()` writes them.
//!
//! The schema and test operations ([`schema`](super::schema), [`test`](super::test)) put
//! `Configuration?.ToJson()` and `Connection?.ToJson()` in their request bodies. Those differ
//! from the serialized form that `AddCdcSinkOperation` sends (the derived `Serialize` of the
//! same types): `CdcSinkConfiguration.ToJson` starts with `Name` and has no `TestMode`,
//! `CdcColumnMapping.ToJson` leaves a `Default` `Type` out, and `SqlConnectionString.ToJson`
//! writes only `Name`, `ConnectionString` and `FactoryName`. The other types write the same
//! properties in the same order either way.

use super::{
    CdcColumnMapping, CdcColumnType, CdcSinkConfiguration, CdcSinkEmbeddedTableConfig,
    CdcSinkLinkedTableConfig, CdcSinkOnDeleteConfig, CdcSinkPostgresSettings, CdcSinkRelationType,
    CdcSinkTableConfig,
};
use crate::documents::operations::etl::sql::SqlConnectionString;
use serde::Serialize;

/// `CdcSinkConfiguration.ToJson()`.
#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
pub(super) struct ConfigurationJson<'a> {
    name: &'a Option<String>,
    task_id: i64,
    disabled: bool,
    connection_string_name: &'a Option<String>,
    mentor_node: &'a Option<String>,
    pin_to_mentor_node: bool,
    tables: Vec<TableJson<'a>>,
    postgres: &'a Option<CdcSinkPostgresSettings>,
    skip_initial_load: bool,
}

impl<'a> From<&'a CdcSinkConfiguration> for ConfigurationJson<'a> {
    fn from(configuration: &'a CdcSinkConfiguration) -> Self {
        Self {
            name: &configuration.name,
            task_id: configuration.task_id,
            disabled: configuration.disabled,
            connection_string_name: &configuration.connection_string_name,
            mentor_node: &configuration.mentor_node,
            pin_to_mentor_node: configuration.pin_to_mentor_node,
            tables: configuration.tables.iter().map(TableJson::from).collect(),
            postgres: &configuration.postgres,
            skip_initial_load: configuration.skip_initial_load,
        }
    }
}

/// `CdcSinkTableConfig.ToJson()`.
#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct TableJson<'a> {
    collection_name: &'a Option<String>,
    source_table_schema: &'a Option<String>,
    source_table_name: &'a Option<String>,
    columns: Vec<ColumnJson<'a>>,
    primary_key_columns: &'a [String],
    patch: &'a Option<String>,
    on_delete: &'a Option<CdcSinkOnDeleteConfig>,
    disabled: bool,
    embedded_tables: Vec<EmbeddedTableJson<'a>>,
    linked_tables: &'a [CdcSinkLinkedTableConfig],
}

impl<'a> From<&'a CdcSinkTableConfig> for TableJson<'a> {
    fn from(table: &'a CdcSinkTableConfig) -> Self {
        Self {
            collection_name: &table.collection_name,
            source_table_schema: &table.source_table_schema,
            source_table_name: &table.source_table_name,
            columns: table.columns.iter().map(ColumnJson::from).collect(),
            primary_key_columns: &table.primary_key_columns,
            patch: &table.patch,
            on_delete: &table.on_delete,
            disabled: table.disabled,
            embedded_tables: table
                .embedded_tables
                .iter()
                .map(EmbeddedTableJson::from)
                .collect(),
            linked_tables: &table.linked_tables,
        }
    }
}

/// `CdcSinkEmbeddedTableConfig.ToJson()`.
#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct EmbeddedTableJson<'a> {
    source_table_schema: &'a Option<String>,
    source_table_name: &'a Option<String>,
    property_name: &'a Option<String>,
    columns: Vec<ColumnJson<'a>>,
    primary_key_columns: &'a [String],
    join_columns: &'a [String],
    #[serde(rename = "Type")]
    relation_type: &'a CdcSinkRelationType,
    patch: &'a Option<String>,
    on_delete: &'a Option<CdcSinkOnDeleteConfig>,
    case_sensitive_keys: bool,
    embedded_tables: Vec<EmbeddedTableJson<'a>>,
    linked_tables: &'a [CdcSinkLinkedTableConfig],
}

impl<'a> From<&'a CdcSinkEmbeddedTableConfig> for EmbeddedTableJson<'a> {
    fn from(table: &'a CdcSinkEmbeddedTableConfig) -> Self {
        Self {
            source_table_schema: &table.source_table_schema,
            source_table_name: &table.source_table_name,
            property_name: &table.property_name,
            columns: table.columns.iter().map(ColumnJson::from).collect(),
            primary_key_columns: &table.primary_key_columns,
            join_columns: &table.join_columns,
            relation_type: &table.relation_type,
            patch: &table.patch,
            on_delete: &table.on_delete,
            case_sensitive_keys: table.case_sensitive_keys,
            embedded_tables: table
                .embedded_tables
                .iter()
                .map(EmbeddedTableJson::from)
                .collect(),
            linked_tables: &table.linked_tables,
        }
    }
}

/// `CdcColumnMapping.ToJson()`: `Type` only when it isn't `Default`.
#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct ColumnJson<'a> {
    column: &'a Option<String>,
    name: &'a Option<String>,
    #[serde(rename = "Type", skip_serializing_if = "Option::is_none")]
    column_type: Option<&'a CdcColumnType>,
}

impl<'a> From<&'a CdcColumnMapping> for ColumnJson<'a> {
    fn from(column: &'a CdcColumnMapping) -> Self {
        Self {
            column: &column.column,
            name: &column.name,
            column_type: (column.column_type != CdcColumnType::Default)
                .then_some(&column.column_type),
        }
    }
}

/// `SqlConnectionString.ToJson()`: `Name`, then `ConnectionString` and `FactoryName`.
#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
pub(super) struct ConnectionJson<'a> {
    name: &'a Option<String>,
    connection_string: &'a Option<String>,
    factory_name: &'a Option<String>,
}

impl<'a> From<&'a SqlConnectionString> for ConnectionJson<'a> {
    fn from(connection: &'a SqlConnectionString) -> Self {
        Self {
            name: &connection.name,
            connection_string: &connection.connection_string,
            factory_name: &connection.factory_name,
        }
    }
}
