//! Ports of the CDC sink configuration in `Raven.Client/Documents/Operations/CdcSink`:
//! `CdcSinkConfiguration`, `CdcSinkTableConfig`, `CdcSinkEmbeddedTableConfig`,
//! `CdcSinkLinkedTableConfig`, `CdcColumnMapping`, `CdcColumnType`, `CdcSinkOnDeleteConfig`,
//! `CdcSinkPostgresSettings` and `CdcSinkRelationType`.
//!
//! Not ported: `Initialize` and the internal `Connection` ([`CdcSinkConfiguration::validate`]
//! takes the connection string as an argument instead), the `IDatabaseTask` methods
//! (`GetDestination`, `GetTaskKey`, …), `CollectAllTablesFlat`, `ForEachEmbeddedTable` and
//! `TableInfo` (server-side helpers), `ToJson`, and the internal `Compare`,
//! `CdcSinkConfigurationCompareDifferences` and `CdcSinkDefaultSchema`.

use crate::documents::operations::connection_strings::ConnectionString;
use crate::documents::operations::etl::sql::SqlConnectionString;
use crate::exceptions::{Error, Result};
use crate::http::server_node::null_as_default;
use crate::util::macros::server_enum;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// Port of `CdcSinkConfiguration`: a CDC sink, which reads the change stream of a relational
/// database (PostgreSQL, SQL Server or MySQL, through a SQL connection string) and writes the
/// rows of its tables as documents.
///
/// ```
/// use ravendb_client::documents::operations::cdc_sink::{
///     CdcColumnMapping, CdcSinkConfiguration, CdcSinkTableConfig,
/// };
///
/// let mut table = CdcSinkTableConfig::new("Orders", "orders", ["id"]);
/// table.columns.push(CdcColumnMapping::new("id", "Id"));
/// table.columns.push(CdcColumnMapping::new("total", "Total"));
/// let sink = CdcSinkConfiguration::new("orders-cdc", "postgres", [table]);
/// assert!(sink.validate(true, None).unwrap().is_empty());
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct CdcSinkConfiguration {
    /// Port of `TaskId`: set by the server.
    pub task_id: i64,
    /// Port of `Disabled`.
    pub disabled: bool,
    /// Port of `Name`.
    pub name: Option<String>,
    /// Port of `MentorNode`.
    pub mentor_node: Option<String>,
    /// Port of `PinToMentorNode`.
    pub pin_to_mentor_node: bool,
    /// Port of `ConnectionStringName`: a SQL connection string to the source database.
    pub connection_string_name: Option<String>,
    /// Port of the internal `TestMode` (always `false` here).
    #[serde(skip_deserializing)]
    test_mode: bool,
    /// Port of `Tables`: the source tables and the collections they fill. At least one.
    #[serde(deserialize_with = "null_as_default")]
    pub tables: Vec<CdcSinkTableConfig>,
    /// Port of `Postgres`: PostgreSQL's publication and replication slot.
    pub postgres: Option<CdcSinkPostgresSettings>,
    /// Port of `SkipInitialLoad`: only changes from now on, not the rows already there.
    pub skip_initial_load: bool,
}

impl CdcSinkConfiguration {
    /// A sink named `name` reading through the connection string `connection_string_name`.
    pub fn new(
        name: impl Into<String>,
        connection_string_name: impl Into<String>,
        tables: impl IntoIterator<Item = CdcSinkTableConfig>,
    ) -> Self {
        Self {
            name: Some(name.into()),
            connection_string_name: Some(connection_string_name.into()),
            tables: tables.into_iter().collect(),
            ..Self::default()
        }
    }

    /// Port of `GetDefaultTaskName`.
    pub fn default_task_name(&self) -> String {
        format!(
            "CDC Sink to {}",
            self.connection_string_name.as_deref().unwrap_or_default()
        )
    }

    /// Port of `Validate`: what is wrong with the sink (an empty list when it is valid).
    /// `validate_name` checks the name; `connection`, when given, is validated too (C#'s
    /// `validateConnection` with an initialized configuration).
    pub fn validate(
        &self,
        validate_name: bool,
        connection: Option<&mut SqlConnectionString>,
    ) -> Result<Vec<String>> {
        let mut errors = Vec::new();
        if validate_name && self.name.as_deref().is_none_or(str::is_empty) {
            errors.push("Name of CDC Sink configuration cannot be empty".to_owned());
        }
        if self
            .connection_string_name
            .as_deref()
            .is_none_or(str::is_empty)
        {
            errors.push("ConnectionStringName cannot be empty".to_owned());
        }
        if let Some(connection) = connection {
            connection.validate(&mut errors)?;
        }
        if self.tables.is_empty() {
            errors.push("'Tables' list cannot be empty.".to_owned());
        }
        let mut unique_names = HashSet::new();
        for table in &self.tables {
            let name = table.collection_name.as_deref().unwrap_or_default();
            if blank(&table.collection_name) {
                errors.push("Table collection name must not be empty".to_owned());
            }
            if blank(&table.source_table_name) {
                errors.push(format!("Table '{name}' must have a source table name"));
            }
            if table.primary_key_columns.is_empty() {
                errors.push(format!(
                    "Table '{name}' must have at least one primary key column"
                ));
            }
            if table.columns.is_empty() {
                errors.push(format!(
                    "Table '{name}' must have at least one column mapping"
                ));
            }
            if !unique_names.insert(name.to_lowercase()) {
                errors.push(format!(
                    "Table name '{name}' is already defined. Table names must be unique"
                ));
            }
            validate_primary_key_columns_exist(
                name,
                &table.primary_key_columns,
                &table.columns,
                &mut errors,
            );
            validate_columns_and_property_names(
                name,
                &table.columns,
                &table.embedded_tables,
                &table.linked_tables,
                &mut errors,
            );
            validate_embedded_tables(&table.embedded_tables, name, &mut errors, 0)?;
            validate_linked_tables(&table.linked_tables, name, &table.columns, &mut errors);
        }
        Ok(errors)
    }
}

fn blank(value: &Option<String>) -> bool {
    value.as_deref().is_none_or(|v| v.trim().is_empty())
}

fn contains_ignore_case(set: &HashSet<String>, value: &str) -> bool {
    set.contains(&value.to_lowercase())
}

fn validate_primary_key_columns_exist(
    table_name: &str,
    primary_key_columns: &[String],
    columns: &[CdcColumnMapping],
    errors: &mut Vec<String>,
) {
    let column_names: HashSet<String> = columns
        .iter()
        .filter_map(|c| c.column.as_deref().map(str::to_lowercase))
        .collect();
    for key in primary_key_columns {
        if !contains_ignore_case(&column_names, key) {
            // C#'s last part of this message isn't an interpolated string, so it shows the
            // braces and the placeholder as they are; so does this one.
            errors.push(format!(
                "Table '{table_name}': primary key column '{key}' is not listed in the column \
                 mappings. Primary key columns must be included in the column mappings so they \
                 are stored in the document — without them, the system cannot identify which \
                 array element to update or delete on subsequent changes. {}",
                "Add a column mapping for this column (e.g. {{ Column = \"{primaryKeyColumns[i]}\", \
                 Name = \"...\" }}) or correct the primary key column name."
            ));
        }
    }
}

fn validate_columns_and_property_names(
    table_name: &str,
    columns: &[CdcColumnMapping],
    embedded_tables: &[CdcSinkEmbeddedTableConfig],
    linked_tables: &[CdcSinkLinkedTableConfig],
    errors: &mut Vec<String>,
) {
    let mut column_names = HashSet::new();
    let mut property_names = HashSet::new();
    for col in columns {
        let Some(column) = col.column.as_deref().filter(|c| !c.trim().is_empty()) else {
            let hint = match col.name.as_deref().filter(|n| !n.trim().is_empty()) {
                Some(name) => format!(" (Name: '{name}')"),
                None => String::new(),
            };
            errors.push(format!(
                "Table '{table_name}': column mapping has an empty Column name{hint}"
            ));
            continue;
        };
        let Some(name) = col.name.as_deref().filter(|n| !n.trim().is_empty()) else {
            errors.push(format!(
                "Table '{table_name}': column '{column}' has an empty Name"
            ));
            continue;
        };
        if !column_names.insert(column.to_lowercase()) {
            errors.push(format!("Table '{table_name}': duplicate column '{column}'"));
        }
        if !property_names.insert(name.to_lowercase()) {
            errors.push(format!(
                "Table '{table_name}': duplicate target name '{name}' (used by multiple columns)"
            ));
        }
    }
    for embedded in embedded_tables {
        if let Some(property) = embedded.property_name.as_deref()
            && !property_names.insert(property.to_lowercase())
        {
            errors.push(format!(
                "Table '{table_name}': property name '{property}' from embedded table '{}' \
                 conflicts with a column mapping or another embedded/linked table",
                embedded.source_table_name.as_deref().unwrap_or_default()
            ));
        }
    }
    for linked in linked_tables {
        if let Some(property) = linked.property_name.as_deref()
            && !property_names.insert(property.to_lowercase())
        {
            errors.push(format!(
                "Table '{table_name}': property name '{property}' from linked table '{}' \
                 conflicts with a column mapping or another embedded/linked table",
                linked.source_table_name.as_deref().unwrap_or_default()
            ));
        }
    }
}

// C# stops a runaway recursion with EnsureSufficientExecutionStack.
const MAX_EMBEDDING_DEPTH: usize = 256;

fn validate_embedded_tables(
    embedded_tables: &[CdcSinkEmbeddedTableConfig],
    parent_name: &str,
    errors: &mut Vec<String>,
    depth: usize,
) -> Result<()> {
    if depth > MAX_EMBEDDING_DEPTH {
        return Err(Error::invalid_operation(
            "The embedded tables are nested too deeply",
        ));
    }
    let mut property_names = HashSet::new();
    for embedded in embedded_tables {
        let source = embedded.source_table_name.as_deref().unwrap_or_default();
        if blank(&embedded.source_table_name) {
            errors.push(format!(
                "Embedded table under '{parent_name}' must have a source table name"
            ));
        } else if source.to_lowercase() == parent_name.to_lowercase() {
            errors.push(format!(
                "Embedded table '{source}' under '{parent_name}' cannot reference its own parent table"
            ));
        }
        match embedded
            .property_name
            .as_deref()
            .filter(|p| !p.trim().is_empty())
        {
            None => errors.push(format!(
                "Embedded table '{source}' under '{parent_name}' must have a property name"
            )),
            Some(property) => {
                if !property_names.insert(property.to_lowercase()) {
                    errors.push(format!(
                        "Embedded table property name '{property}' under '{parent_name}' is \
                         already defined. Property names must be unique within the same parent"
                    ));
                }
            }
        }
        if embedded.join_columns.is_empty() {
            errors.push(format!(
                "Embedded table '{source}' under '{parent_name}' must have join columns"
            ));
        }
        if embedded.primary_key_columns.is_empty() {
            errors.push(format!(
                "Embedded table '{source}' under '{parent_name}' must have primary key columns"
            ));
        }
        if embedded.columns.is_empty() {
            errors.push(format!(
                "Embedded table '{source}' under '{parent_name}' must have at least one column mapping"
            ));
        }
        validate_join_columns_are_source_columns(
            &format!("Embedded table '{source}' under '{parent_name}'"),
            &embedded.join_columns,
            &embedded.columns,
            errors,
        );
        validate_primary_key_columns_exist(
            source,
            &embedded.primary_key_columns,
            &embedded.columns,
            errors,
        );
        validate_columns_and_property_names(
            source,
            &embedded.columns,
            &embedded.embedded_tables,
            &embedded.linked_tables,
            errors,
        );
        validate_embedded_tables(&embedded.embedded_tables, source, errors, depth + 1)?;
        validate_linked_tables(&embedded.linked_tables, source, &embedded.columns, errors);
    }
    Ok(())
}

fn validate_linked_tables(
    linked_tables: &[CdcSinkLinkedTableConfig],
    parent_name: &str,
    parent_columns: &[CdcColumnMapping],
    errors: &mut Vec<String>,
) {
    let mut property_names = HashSet::new();
    for linked in linked_tables {
        let source = linked.source_table_name.as_deref().unwrap_or_default();
        if blank(&linked.source_table_name) {
            errors.push(format!(
                "Linked table under '{parent_name}' must have a source table name"
            ));
        }
        match linked
            .property_name
            .as_deref()
            .filter(|p| !p.trim().is_empty())
        {
            None => errors.push(format!(
                "Linked table '{source}' under '{parent_name}' must have a property name"
            )),
            Some(property) => {
                if !property_names.insert(property.to_lowercase()) {
                    errors.push(format!(
                        "Linked table property name '{property}' under '{parent_name}' is \
                         already defined. Property names must be unique within the same parent"
                    ));
                }
            }
        }
        if blank(&linked.linked_collection_name) {
            errors.push(format!(
                "Linked table '{source}' under '{parent_name}' must have a linked collection name"
            ));
        }
        if linked.join_columns.is_empty() {
            errors.push(format!(
                "Linked table '{source}' under '{parent_name}' must have join columns"
            ));
        }
        validate_join_columns_are_source_columns(
            &format!("Linked table '{source}' under '{parent_name}'"),
            &linked.join_columns,
            parent_columns,
            errors,
        );
    }
}

fn validate_join_columns_are_source_columns(
    description: &str,
    join_columns: &[String],
    columns: &[CdcColumnMapping],
    errors: &mut Vec<String>,
) {
    let same = |a: Option<&str>, b: &str| a.is_some_and(|a| a.to_lowercase() == b.to_lowercase());
    for join_column in join_columns {
        if join_column.trim().is_empty() {
            errors.push(format!("{description}: join column names cannot be empty"));
            continue;
        }
        let mut renamed_from = None;
        for col in columns {
            if same(col.column.as_deref(), join_column) {
                renamed_from = None;
                break;
            }
            if renamed_from.is_none() && same(col.name.as_deref(), join_column) {
                renamed_from = col.column.clone();
            }
        }
        if let Some(column) = renamed_from {
            errors.push(format!(
                "{description}: join column '{join_column}' is a mapped property name, not a \
                 source column. Join columns must name source columns - use '{column}' instead."
            ));
        }
    }
}

/// Port of `CdcSinkTableConfig`: a source table and the collection its rows go to.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct CdcSinkTableConfig {
    /// Port of `CollectionName`: the collection the documents go to (unique in the sink).
    pub collection_name: Option<String>,
    /// Port of `SourceTableSchema`: the provider's default schema when `None`.
    pub source_table_schema: Option<String>,
    /// Port of `SourceTableName`.
    pub source_table_name: Option<String>,
    /// Port of `Columns`: which columns become which properties. At least one.
    #[serde(deserialize_with = "null_as_default")]
    pub columns: Vec<CdcColumnMapping>,
    /// Port of `PrimaryKeyColumns`: they make the document id; they must be mapped too.
    #[serde(deserialize_with = "null_as_default")]
    pub primary_key_columns: Vec<String>,
    /// Port of `Patch`: a script run on each document after it is written.
    pub patch: Option<String>,
    /// Port of `OnDelete`: what a deleted row does.
    pub on_delete: Option<CdcSinkOnDeleteConfig>,
    /// Port of `Disabled`.
    pub disabled: bool,
    /// Port of `EmbeddedTables`: child tables stored inside the documents.
    #[serde(deserialize_with = "null_as_default")]
    pub embedded_tables: Vec<CdcSinkEmbeddedTableConfig>,
    /// Port of `LinkedTables`: tables referenced by document id.
    #[serde(deserialize_with = "null_as_default")]
    pub linked_tables: Vec<CdcSinkLinkedTableConfig>,
}

impl CdcSinkTableConfig {
    /// The table `source_table_name` into `collection_name`, keyed by `primary_key_columns`
    /// (map them in [`columns`](Self::columns) too).
    pub fn new(
        collection_name: impl Into<String>,
        source_table_name: impl Into<String>,
        primary_key_columns: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        Self {
            collection_name: Some(collection_name.into()),
            source_table_name: Some(source_table_name.into()),
            primary_key_columns: primary_key_columns.into_iter().map(Into::into).collect(),
            ..Self::default()
        }
    }
}

/// Port of `CdcSinkEmbeddedTableConfig`: a child table stored inside its parent's documents.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct CdcSinkEmbeddedTableConfig {
    /// Port of `SourceTableSchema`.
    pub source_table_schema: Option<String>,
    /// Port of `SourceTableName`.
    pub source_table_name: Option<String>,
    /// Port of `PropertyName`: the parent property that holds the rows.
    pub property_name: Option<String>,
    /// Port of `Columns`.
    #[serde(deserialize_with = "null_as_default")]
    pub columns: Vec<CdcColumnMapping>,
    /// Port of `PrimaryKeyColumns`.
    #[serde(deserialize_with = "null_as_default")]
    pub primary_key_columns: Vec<String>,
    /// Port of `JoinColumns`: the source columns that reference the parent.
    #[serde(deserialize_with = "null_as_default")]
    pub join_columns: Vec<String>,
    /// Port of `Type`: an array, a map or a single value.
    #[serde(rename = "Type")]
    pub relation_type: CdcSinkRelationType,
    /// Port of `Patch`.
    pub patch: Option<String>,
    /// Port of `OnDelete`.
    pub on_delete: Option<CdcSinkOnDeleteConfig>,
    /// Port of `CaseSensitiveKeys`: for a map, whether keys differing only in case differ.
    pub case_sensitive_keys: bool,
    /// Port of `EmbeddedTables`.
    #[serde(deserialize_with = "null_as_default")]
    pub embedded_tables: Vec<CdcSinkEmbeddedTableConfig>,
    /// Port of `LinkedTables`.
    #[serde(deserialize_with = "null_as_default")]
    pub linked_tables: Vec<CdcSinkLinkedTableConfig>,
}

/// Port of `CdcSinkLinkedTableConfig`: a table whose rows are referenced by document id.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct CdcSinkLinkedTableConfig {
    /// Port of `SourceTableSchema`.
    pub source_table_schema: Option<String>,
    /// Port of `SourceTableName`.
    pub source_table_name: Option<String>,
    /// Port of `PropertyName`: the property that holds the reference.
    pub property_name: Option<String>,
    /// Port of `JoinColumns`: source columns of the parent table.
    #[serde(deserialize_with = "null_as_default")]
    pub join_columns: Vec<String>,
    /// Port of `LinkedCollectionName`: the referenced documents' collection.
    pub linked_collection_name: Option<String>,
}

server_enum! {
    /// Port of `CdcColumnType`.
    pub enum CdcColumnType {
        /// `Default`: the column's value.
        Default,
        /// `Json`: the column holds JSON, stored as an object.
        Json,
        /// `Attachment`: the column's bytes become an attachment.
        Attachment,
    }
}

/// Port of `CdcColumnMapping`: a source column and the property it becomes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct CdcColumnMapping {
    /// Port of `Column`: the source column.
    pub column: Option<String>,
    /// Port of `Name`: the property.
    pub name: Option<String>,
    /// Port of `Type`.
    #[serde(rename = "Type")]
    pub column_type: CdcColumnType,
}

impl CdcColumnMapping {
    /// The column `column` as the property `name`.
    pub fn new(column: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            column: Some(column.into()),
            name: Some(name.into()),
            column_type: CdcColumnType::Default,
        }
    }
}

/// Port of `CdcSinkOnDeleteConfig`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct CdcSinkOnDeleteConfig {
    /// Port of `Patch`: run instead of deleting.
    pub patch: Option<String>,
    /// Port of `IgnoreDeletes`: keep the documents of deleted rows.
    pub ignore_deletes: bool,
}

/// Port of `CdcSinkPostgresSettings`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct CdcSinkPostgresSettings {
    /// Port of `PublicationName`.
    pub publication_name: Option<String>,
    /// Port of `SlotName`: the replication slot.
    pub slot_name: Option<String>,
}

server_enum! {
    /// Port of `CdcSinkRelationType`: how an embedded table's rows are stored.
    pub enum CdcSinkRelationType {
        /// `Array`.
        Array,
        /// `Map`: an object keyed by primary key.
        Map,
        /// `Value`: a single row.
        Value,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_as_csharp() {
        let mut table = CdcSinkTableConfig::new("Orders", "orders", ["id"]);
        table.columns = vec![
            CdcColumnMapping::new("total", "Total"),
            CdcColumnMapping::new("TOTAL", "Sum"),
        ];
        table.linked_tables.push(CdcSinkLinkedTableConfig {
            source_table_name: Some("customers".to_owned()),
            property_name: Some("Total".to_owned()),
            join_columns: vec!["Sum".to_owned()],
            linked_collection_name: Some("Customers".to_owned()),
            ..CdcSinkLinkedTableConfig::default()
        });
        let sink = CdcSinkConfiguration::new("", "pg", [table.clone(), table]);
        let errors = sink.validate(true, None).unwrap();
        assert_eq!(errors[0], "Name of CDC Sink configuration cannot be empty");
        assert!(errors[1].starts_with("Table 'Orders': primary key column 'id' is not listed"));
        assert!(errors[1].ends_with(
            "subsequent changes. Add a column mapping for this column (e.g. {{ Column = \"{primaryKeyColumns[i]}\", Name = \"...\" }}) or correct the primary key column name."
        ));
        assert_eq!(errors[2], "Table 'Orders': duplicate column 'TOTAL'");
        assert_eq!(
            errors[3],
            "Table 'Orders': property name 'Total' from linked table 'customers' conflicts with a column mapping or another embedded/linked table"
        );
        assert_eq!(
            errors[4],
            "Linked table 'customers' under 'Orders': join column 'Sum' is a mapped property name, not a source column. Join columns must name source columns - use 'TOTAL' instead."
        );
        assert_eq!(
            errors[5],
            "Table name 'Orders' is already defined. Table names must be unique"
        );
    }
}
