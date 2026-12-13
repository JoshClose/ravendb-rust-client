//! Port of `Raven.Client.Documents.Operations.CdcSink.Schema` (7.2): reading the tables of a
//! CDC sink's source database before the sink is set up.
//!
//! [`GetCdcSinkSchemaOperation`] returns a [`CdcSinkSourceSchema`]: the source's tables with
//! their columns, primary keys and foreign keys, and what stands in the way of capturing
//! their changes. The names line up with the configuration's: a
//! [`CdcSinkSourceTable`] has what a [`CdcSinkTableConfig`](super::CdcSinkTableConfig) needs,
//! and a [`CdcSinkSourceColumn`] what a [`CdcColumnMapping`](super::CdcColumnMapping) needs.
//!
//! In C# the operation and its request are `internal` (RavenDB's Studio calls the endpoint);
//! the result types are public. Here the operation is public too.

use super::CdcColumnType;
use super::to_json::ConnectionJson;
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::MaintenanceOperation;
use crate::documents::operations::etl::sql::SqlConnectionString;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::server_node::null_as_default;
use crate::http::{RavenCommand, RavenRequest, RequestBody, ServerNode};
use serde::{Deserialize, Serialize, Serializer};
use std::fmt;

/// Port of `CdcSinkSourceColumn`: a column of a source table.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct CdcSinkSourceColumn {
    /// Port of `Name`: the column, as [`CdcColumnMapping::column`](super::CdcColumnMapping)
    /// names it.
    pub name: Option<String>,
    /// Port of `NativeType`: the type as the source database names it, such as `integer`,
    /// `text` or `jsonb`.
    pub native_type: Option<String>,
    /// Port of `SuggestedType`: how a sink would store the column unless told otherwise.
    /// `Json` for JSON columns, `Attachment` for binary ones, `Default` for the rest.
    pub suggested_type: CdcColumnType,
    /// Port of `IsPrimaryKey`: the column is part of the table's primary key.
    pub is_primary_key: bool,
    /// Port of `IsCdcCapturable`: a sink can read the column's changes.
    pub is_cdc_capturable: bool,
    /// Port of `UnsupportedReason`: why not, when
    /// [`is_cdc_capturable`](Self::is_cdc_capturable) is `false`.
    pub unsupported_reason: Option<String>,
}

/// Port of `CdcSinkSourceForeignKey`: a foreign key from a source table to another table.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct CdcSinkSourceForeignKey {
    /// Port of `Columns`: the referencing columns, in the key's order.
    #[serde(deserialize_with = "null_as_default")]
    pub columns: Vec<String>,
    /// Port of `ReferencedSchema`.
    pub referenced_schema: Option<String>,
    /// Port of `ReferencedTable`.
    pub referenced_table: Option<String>,
    /// Port of `ReferencedColumns`: the referenced columns, matching
    /// [`columns`](Self::columns) one to one.
    #[serde(deserialize_with = "null_as_default")]
    pub referenced_columns: Vec<String>,
}

/// Port of `CdcSinkSourceTable`: a table of the source database.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct CdcSinkSourceTable {
    /// Port of `SourceTableSchema`.
    pub source_table_schema: Option<String>,
    /// Port of `SourceTableName`.
    pub source_table_name: Option<String>,
    /// Port of `Columns`.
    #[serde(deserialize_with = "null_as_default")]
    pub columns: Vec<CdcSinkSourceColumn>,
    /// Port of `PrimaryKeyColumns`: the names of the primary key's columns.
    #[serde(deserialize_with = "null_as_default")]
    pub primary_key_columns: Vec<String>,
    /// Port of `ForeignKeys`: the table's foreign keys, which suggest linked tables.
    #[serde(deserialize_with = "null_as_default")]
    pub foreign_keys: Vec<CdcSinkSourceForeignKey>,
    /// Port of `IsCdcEnabled`: change capture is on for the table at the source. Always
    /// `true` for PostgreSQL and MySQL, where it isn't set per table.
    pub is_cdc_enabled: bool,
    /// Port of `UnsupportedReason`: set when a sink can't capture the table at all.
    pub unsupported_reason: Option<String>,
    /// Port of `Warnings`: findings that leave the table usable, such as a PostgreSQL
    /// `REPLICA IDENTITY` that doesn't identify deleted rows.
    #[serde(deserialize_with = "null_as_default")]
    pub warnings: Vec<String>,
}

/// Port of `CdcSinkSourceSchema`: the result of [`GetCdcSinkSchemaOperation`].
///
/// The server answers a request it can't serve (an unknown connection string, a source it
/// can't reach, PostgreSQL's `wal_level` not being `logical`) with a schema whose
/// [`errors`](Self::errors) say why, not with an error response: check
/// [`success`](Self::success).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct CdcSinkSourceSchema {
    /// Port of `CatalogName`: the source database's name.
    pub catalog_name: Option<String>,
    /// Port of `Tables`.
    #[serde(deserialize_with = "null_as_default")]
    pub tables: Vec<CdcSinkSourceTable>,
    /// Port of `Errors`: what failed for the whole request, or blocks every sink on this
    /// connection. A table's own problems are in the table.
    #[serde(deserialize_with = "null_as_default")]
    pub errors: Vec<String>,
    /// Port of `HasPermissionToSetup`: the connection's user may set change capture up at
    /// the source (for PostgreSQL, create the publication and the replication slot). When
    /// `false`, an administrator has to.
    pub has_permission_to_setup: bool,
    /// Port of `Warnings`: findings about the connection that don't block a sink.
    #[serde(deserialize_with = "null_as_default")]
    pub warnings: Vec<String>,
}

impl CdcSinkSourceSchema {
    /// Port of `Success`: there are no [`errors`](Self::errors). Warnings don't count.
    pub fn success(&self) -> bool {
        self.errors.is_empty()
    }
}

/// As C#'s `ToJson` writes it, with the computed `Success` last.
impl Serialize for CdcSinkSourceSchema {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        #[serde(rename_all = "PascalCase")]
        struct Json<'a> {
            catalog_name: &'a Option<String>,
            tables: &'a [CdcSinkSourceTable],
            errors: &'a [String],
            has_permission_to_setup: bool,
            warnings: &'a [String],
            success: bool,
        }
        Json {
            catalog_name: &self.catalog_name,
            tables: &self.tables,
            errors: &self.errors,
            has_permission_to_setup: self.has_permission_to_setup,
            warnings: &self.warnings,
            success: self.success(),
        }
        .serialize(serializer)
    }
}

/// C#'s internal `CdcSinkSchemaRequest`, the body of `POST …/admin/cdc-sink/schema`.
#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct CdcSinkSchemaRequest<'a> {
    connection: Option<ConnectionJson<'a>>,
    connection_string_name: Option<&'a str>,
    schemas: Option<&'a [String]>,
}

/// Where [`GetCdcSinkSchemaOperation`] reads the schema from.
#[derive(Debug, Clone)]
enum Source {
    Connection(Box<SqlConnectionString>),
    ConnectionStringName(String),
}

/// Reads the tables of a CDC sink's source database, with their columns, keys and what a
/// sink can capture of them (C#'s internal `GetCdcSinkSchemaOperation`). Nothing changes at
/// the source or in the database. It needs database admin rights.
///
/// ```no_run
/// # async fn example(store: &ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// use ravendb_client::documents::operations::cdc_sink::schema::GetCdcSinkSchemaOperation;
///
/// let schema = store
///     .maintenance()
///     .send(GetCdcSinkSchemaOperation::with_connection_string_name("orders-db").schemas(["sales"]))
///     .await?;
/// for table in &schema.tables {
///     println!("{:?}: key {:?}", table.source_table_name, table.primary_key_columns);
/// }
/// # Ok(()) }
/// ```
#[derive(Debug, Clone)]
pub struct GetCdcSinkSchemaOperation {
    source: Source,
    schemas: Option<Vec<String>>,
}

impl GetCdcSinkSchemaOperation {
    /// Port of `GetCdcSinkSchemaOperation(SqlConnectionString connection, …)`: reads through
    /// `connection`, which doesn't have to be saved in the database.
    pub fn with_connection(connection: SqlConnectionString) -> Self {
        Self {
            source: Source::Connection(Box::new(connection)),
            schemas: None,
        }
    }

    /// Port of `GetCdcSinkSchemaOperation(string connectionStringName, …)`: reads through
    /// the database's SQL connection string of that name.
    pub fn with_connection_string_name(name: impl Into<String>) -> Self {
        Self {
            source: Source::ConnectionStringName(name.into()),
            schemas: None,
        }
    }

    /// Port of the constructors' `schemas`: the schemas to read. Only PostgreSQL uses it;
    /// it reads `public` when none is given. A name must be a plain identifier (letters,
    /// digits and `_`, not starting with a digit), or the server reports an error.
    pub fn schemas<I, S>(mut self, schemas: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.schemas = Some(schemas.into_iter().map(Into::into).collect());
        self
    }
}

impl MaintenanceOperation for GetCdcSinkSchemaOperation {
    type Command = GetCdcSinkSchemaCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        let (connection, connection_string_name) = match &self.source {
            Source::Connection(connection) => (Some(ConnectionJson::from(&**connection)), None),
            Source::ConnectionStringName(name) => (None, Some(name.as_str())),
        };
        Ok(GetCdcSinkSchemaCommand {
            body: RequestBody::json(&CdcSinkSchemaRequest {
                connection,
                connection_string_name,
                schemas: self.schemas.as_deref(),
            })?,
            result: None,
        })
    }
}

/// `POST /databases/{database}/admin/cdc-sink/schema` (C#'s private
/// `GetCdcSinkSchemaCommand`). A read request, although it is a `POST`: it changes nothing.
#[derive(Clone)]
pub struct GetCdcSinkSchemaCommand {
    body: RequestBody,
    result: Option<CdcSinkSourceSchema>,
}

/// The body can hold a connection string, so it isn't printed.
impl fmt::Debug for GetCdcSinkSchemaCommand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GetCdcSinkSchemaCommand")
            .field("result", &self.result)
            .finish_non_exhaustive()
    }
}

impl RavenCommand for GetCdcSinkSchemaCommand {
    type Result = CdcSinkSourceSchema;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::post(format!(
            "{}/databases/{}/admin/cdc-sink/schema",
            node.url, node.database
        ))
        .with_body(self.body.clone()))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        let Some(response) = response else {
            return Err(Error::invalid_response());
        };
        self.result = Some(
            serde_json::from_slice(response)
                .map_err(|e| Error::deserialization("the CDC sink source schema", e))?,
        );
        Ok(())
    }

    fn into_result(self) -> CdcSinkSourceSchema {
        take_result(self.result, "GetCdcSinkSchemaCommand")
    }
}
