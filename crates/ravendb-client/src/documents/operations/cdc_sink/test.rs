//! Port of `Raven.Client.Documents.Operations.CdcSink.Test` (7.2): trying a CDC sink out
//! before it is added.
//!
//! - [`TestCdcSinkMappingOperation`] previews a table's mapping: it reads rows of the source
//!   table and returns the documents the sink would write for them, patches included.
//! - [`VerifyCdcSinkOperation`] is a dry run: the server reads one row of every table the
//!   way a running sink would, and reports which tables it reached.
//!
//! Neither saves a task or a document. In C# all of these types are `internal` (RavenDB's
//! Studio calls the endpoints); here they are public.

use super::CdcSinkConfiguration;
use super::to_json::{ConfigurationJson, ConnectionJson};
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::MaintenanceOperation;
use crate::documents::operations::etl::sql::SqlConnectionString;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::server_node::null_as_default;
use crate::http::{RavenCommand, RavenRequest, RequestBody, ServerNode};
use crate::util::macros::server_enum;
use serde::{Deserialize, Serialize};
use std::fmt;

server_enum! {
    /// Port of `TestCdcSinkRowSelector`: which rows [`TestCdcSinkMappingOperation`] reads.
    pub enum TestCdcSinkRowSelector {
        /// `First`: the table's first rows, as many as
        /// [`max_rows`](TestCdcSinkMappingOperation::max_rows).
        First,
        /// `ByPrimaryKey`: the row with the given
        /// [primary key values](TestCdcSinkMappingOperation::primary_key_values).
        ByPrimaryKey,
    }
}

server_enum! {
    /// Port of `TestCdcSinkOperation`: what [`TestCdcSinkMappingOperation`] pretends happened
    /// to the rows. An enum, despite its name.
    pub enum TestCdcSinkOperation {
        /// `Upsert`: the row was inserted or updated, so the table's `patch` runs.
        Upsert,
        /// `Delete`: the row was deleted, so the table's `on_delete` applies.
        Delete,
    }
}

/// Port of `TestCdcSinkRowResult`: what a sink would do with one source row.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct TestCdcSinkRowResult {
    /// Port of `DocumentId`: the id of the row's document.
    pub document_id: Option<String>,
    /// Port of `Document`: the document after mapping and patching, as JSON text (parse it
    /// to read its properties). When the script deleted or put a document itself, this is
    /// the document before the patch.
    pub document: Option<String>,
    /// Port of `SourceRow`: the row as read from the source, as JSON text.
    pub source_row: Option<String>,
    /// Port of `WouldDelete`: a [`Delete`](TestCdcSinkOperation::Delete) would delete the
    /// document (the table doesn't ignore deletes).
    pub would_delete: bool,
    /// Port of `IgnoreDeletes`: the table's `on_delete.ignore_deletes`.
    pub ignore_deletes: bool,
    /// Port of `DebugOutput`: what the patch script passed to `output()`.
    pub debug_output: Option<Vec<String>>,
    /// Port of `Error`: set when this row failed, for example when its patch threw. Other
    /// rows are not affected.
    pub error: Option<String>,
}

/// Port of `TestCdcSinkMappingResult`: the result of [`TestCdcSinkMappingOperation`].
///
/// The server answers a request it can't serve (an invalid configuration, a source it can't
/// reach, a table the configuration doesn't have) with [`errors`](Self::errors), not with an
/// error response.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct TestCdcSinkMappingResult {
    /// Port of `Results`: one entry per row read.
    #[serde(deserialize_with = "null_as_default")]
    pub results: Vec<TestCdcSinkRowResult>,
    /// Port of `Errors`: what kept the whole preview from running. A row's own failure is
    /// in its [`TestCdcSinkRowResult::error`].
    #[serde(deserialize_with = "null_as_default")]
    pub errors: Vec<String>,
    /// Port of `Warnings`: notes that leave the results valid, such as that embedded and
    /// linked tables are not part of a preview.
    #[serde(deserialize_with = "null_as_default")]
    pub warnings: Vec<String>,
}

/// C#'s internal `TestCdcSinkMappingRequest`, the body of `POST …/admin/cdc-sink/test`.
#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct TestCdcSinkMappingRequest<'a> {
    configuration: ConfigurationJson<'a>,
    connection: Option<ConnectionJson<'a>>,
    source_table_schema: Option<&'a str>,
    source_table_name: &'a str,
    row_selector: &'a TestCdcSinkRowSelector,
    primary_key_values: Option<&'a [String]>,
    operation: &'a TestCdcSinkOperation,
    max_rows: i32,
}

/// Previews how a CDC sink would turn rows of one of its tables into documents (C#'s
/// internal `TestCdcSinkMappingOperation` with its `TestCdcSinkMappingRequest`). The server
/// reads the rows from the source and runs the table's column mapping and patch on them;
/// nothing is saved. Embedded and linked tables are not part of the preview. It needs
/// database admin rights.
///
/// ```no_run
/// # async fn example(
/// #     store: &ravendb_client::DocumentStore,
/// #     sink: ravendb_client::documents::operations::cdc_sink::CdcSinkConfiguration,
/// # ) -> ravendb_client::Result<()> {
/// use ravendb_client::documents::operations::cdc_sink::test::TestCdcSinkMappingOperation;
///
/// let preview = store
///     .maintenance()
///     .send(TestCdcSinkMappingOperation::new(sink, "orders").max_rows(5))
///     .await?;
/// for row in &preview.results {
///     println!("{:?}: {:?}", row.document_id, row.document);
/// }
/// # Ok(()) }
/// ```
#[derive(Debug, Clone)]
pub struct TestCdcSinkMappingOperation {
    configuration: CdcSinkConfiguration,
    connection: Option<SqlConnectionString>,
    source_table_schema: Option<String>,
    source_table_name: String,
    row_selector: TestCdcSinkRowSelector,
    primary_key_values: Option<Vec<String>>,
    operation: TestCdcSinkOperation,
    max_rows: i32,
}

impl TestCdcSinkMappingOperation {
    /// A preview of the first row of `source_table_name`, one of `configuration`'s tables,
    /// as an upsert (C#'s `Configuration` and `SourceTableName`, with the request's
    /// defaults).
    pub fn new(configuration: CdcSinkConfiguration, source_table_name: impl Into<String>) -> Self {
        Self {
            configuration,
            connection: None,
            source_table_schema: None,
            source_table_name: source_table_name.into(),
            row_selector: TestCdcSinkRowSelector::First,
            primary_key_values: None,
            operation: TestCdcSinkOperation::Upsert,
            max_rows: 1,
        }
    }

    /// Port of `Connection`: reads through `connection`, which doesn't have to be saved in
    /// the database. Without it, the server uses the saved SQL connection string that the
    /// configuration names.
    pub fn connection(mut self, connection: SqlConnectionString) -> Self {
        self.connection = Some(connection);
        self
    }

    /// Port of `SourceTableSchema`: the schema of the table, as the configuration's table
    /// has it.
    pub fn source_table_schema(mut self, schema: impl Into<String>) -> Self {
        self.source_table_schema = Some(schema.into());
        self
    }

    /// Port of `RowSelector`. [`First`](TestCdcSinkRowSelector::First) unless set.
    pub fn row_selector(mut self, row_selector: TestCdcSinkRowSelector) -> Self {
        self.row_selector = row_selector;
        self
    }

    /// Port of `PrimaryKeyValues`: the key of the row to read, one value per primary key
    /// column of the configuration's table, in that order. Used with
    /// [`ByPrimaryKey`](TestCdcSinkRowSelector::ByPrimaryKey).
    pub fn primary_key_values<I, S>(mut self, values: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.primary_key_values = Some(values.into_iter().map(Into::into).collect());
        self
    }

    /// Reads the one row with this primary key: sets
    /// [`row_selector`](Self::row_selector) to
    /// [`ByPrimaryKey`](TestCdcSinkRowSelector::ByPrimaryKey),
    /// [`primary_key_values`](Self::primary_key_values) to `values` and
    /// [`max_rows`](Self::max_rows) to 1.
    pub fn by_primary_key<I, S>(self, values: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.row_selector(TestCdcSinkRowSelector::ByPrimaryKey)
            .primary_key_values(values)
            .max_rows(1)
    }

    /// Port of `Operation`. [`Upsert`](TestCdcSinkOperation::Upsert) unless set.
    pub fn operation(mut self, operation: TestCdcSinkOperation) -> Self {
        self.operation = operation;
        self
    }

    /// Port of `MaxRows`: how many rows to read with
    /// [`First`](TestCdcSinkRowSelector::First). 1 unless set; the server allows at most
    /// 5,000, and only 1 with [`ByPrimaryKey`](TestCdcSinkRowSelector::ByPrimaryKey).
    pub fn max_rows(mut self, max_rows: i32) -> Self {
        self.max_rows = max_rows;
        self
    }
}

impl MaintenanceOperation for TestCdcSinkMappingOperation {
    type Command = TestCdcSinkMappingCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        Ok(TestCdcSinkMappingCommand {
            body: RequestBody::json(&TestCdcSinkMappingRequest {
                configuration: ConfigurationJson::from(&self.configuration),
                connection: self.connection.as_ref().map(ConnectionJson::from),
                source_table_schema: self.source_table_schema.as_deref(),
                source_table_name: &self.source_table_name,
                row_selector: &self.row_selector,
                primary_key_values: self.primary_key_values.as_deref(),
                operation: &self.operation,
                max_rows: self.max_rows,
            })?,
            result: None,
        })
    }
}

/// `POST /databases/{database}/admin/cdc-sink/test` (C#'s private
/// `TestCdcSinkMappingCommand`). A read request, although it is a `POST`: it changes nothing.
#[derive(Clone)]
pub struct TestCdcSinkMappingCommand {
    body: RequestBody,
    result: Option<TestCdcSinkMappingResult>,
}

/// The body can hold a connection string, so it isn't printed.
impl fmt::Debug for TestCdcSinkMappingCommand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TestCdcSinkMappingCommand")
            .field("result", &self.result)
            .finish_non_exhaustive()
    }
}

impl RavenCommand for TestCdcSinkMappingCommand {
    type Result = TestCdcSinkMappingResult;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::post(format!(
            "{}/databases/{}/admin/cdc-sink/test",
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
                .map_err(|e| Error::deserialization("the CDC sink mapping test result", e))?,
        );
        Ok(())
    }

    fn into_result(self) -> TestCdcSinkMappingResult {
        take_result(self.result, "TestCdcSinkMappingCommand")
    }
}

/// Port of `CdcTestResult`: the result of [`VerifyCdcSinkOperation`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct CdcTestResult {
    /// Port of `Success`: the server read every table.
    pub success: bool,
    /// Port of `Error`: why the dry run failed, when it did.
    pub error: Option<String>,
    /// Port of `CompletedTables`: the tables the server reached, as `schema.table`.
    #[serde(deserialize_with = "null_as_default")]
    pub completed_tables: Vec<String>,
    /// Port of `Warnings`: findings that didn't stop the dry run, such as a table whose
    /// deletes a sink couldn't route.
    #[serde(deserialize_with = "null_as_default")]
    pub warnings: Vec<String>,
}

/// C#'s internal `CdcTestRequest`, the body of `POST …/admin/cdc-sink/dry-run`.
#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct CdcTestRequest<'a> {
    configuration: ConfigurationJson<'a>,
    connection: Option<ConnectionJson<'a>>,
}

/// Checks that a CDC sink would work, without adding it (C#'s internal
/// `VerifyCdcSinkOperation` with its `CdcTestRequest`). The server connects to the source as
/// a running sink would and reads one row of every table in the configuration. It saves no
/// task, document or progress, and removes whatever change capture it set up at the source
/// for the run. It needs database admin rights.
///
/// Give the [`connection`](Self::connection): RavenDB 7.2.11 runs a dry run only through a
/// connection sent with the request. Without one it doesn't look the configuration's saved
/// connection string up, and the result's error is `CDC is not supported for provider ''`.
///
/// ```no_run
/// # async fn example(
/// #     store: &ravendb_client::DocumentStore,
/// #     sink: ravendb_client::documents::operations::cdc_sink::CdcSinkConfiguration,
/// #     connection: ravendb_client::documents::operations::etl::sql::SqlConnectionString,
/// # ) -> ravendb_client::Result<()> {
/// use ravendb_client::documents::operations::cdc_sink::test::VerifyCdcSinkOperation;
///
/// let check = store
///     .maintenance()
///     .send(VerifyCdcSinkOperation::new(sink).connection(connection))
///     .await?;
/// if !check.success {
///     println!("the sink would fail: {:?}", check.error);
/// }
/// # Ok(()) }
/// ```
#[derive(Debug, Clone)]
pub struct VerifyCdcSinkOperation {
    configuration: CdcSinkConfiguration,
    connection: Option<SqlConnectionString>,
}

impl VerifyCdcSinkOperation {
    /// A dry run of `configuration` (C#'s `CdcTestRequest.Configuration`).
    pub fn new(configuration: CdcSinkConfiguration) -> Self {
        Self {
            configuration,
            connection: None,
        }
    }

    /// Port of `CdcTestRequest.Connection`: reads through `connection`, which doesn't have
    /// to be saved in the database. RavenDB 7.2.11 needs it (see the type's description).
    pub fn connection(mut self, connection: SqlConnectionString) -> Self {
        self.connection = Some(connection);
        self
    }
}

impl MaintenanceOperation for VerifyCdcSinkOperation {
    type Command = VerifyCdcSinkCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        Ok(VerifyCdcSinkCommand {
            body: RequestBody::json(&CdcTestRequest {
                configuration: ConfigurationJson::from(&self.configuration),
                connection: self.connection.as_ref().map(ConnectionJson::from),
            })?,
            result: None,
        })
    }
}

/// `POST /databases/{database}/admin/cdc-sink/dry-run` (C#'s private
/// `VerifyCdcSinkCommand`). Not a read request: the run sets change capture up at the source
/// and removes it again.
#[derive(Clone)]
pub struct VerifyCdcSinkCommand {
    body: RequestBody,
    result: Option<CdcTestResult>,
}

/// The body can hold a connection string, so it isn't printed.
impl fmt::Debug for VerifyCdcSinkCommand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VerifyCdcSinkCommand")
            .field("result", &self.result)
            .finish_non_exhaustive()
    }
}

impl RavenCommand for VerifyCdcSinkCommand {
    type Result = CdcTestResult;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::post(format!(
            "{}/databases/{}/admin/cdc-sink/dry-run",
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
                .map_err(|e| Error::deserialization("the CDC sink dry-run result", e))?,
        );
        Ok(())
    }

    fn into_result(self) -> CdcTestResult {
        take_result(self.result, "VerifyCdcSinkCommand")
    }
}
