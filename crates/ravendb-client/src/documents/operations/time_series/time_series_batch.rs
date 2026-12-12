//! Port of `Raven.Client/Documents/Operations/TimeSeries/TimeSeriesBatchOperation.cs`.

use super::TimeSeriesOperation;
use crate::documents::DocumentStore;
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::Operation;
use crate::exceptions::Result;
use crate::http::{HttpCache, RavenCommand, RavenRequest, RequestBody, ResponseType, ServerNode};
use crate::util::escape_data_string;

/// Appends, deletes and increments entries of one time series of a document in one request.
/// The document must exist.
///
/// ```no_run
/// use ravendb_client::documents::operations::time_series::{
///     AppendOperation, TimeSeriesBatchOperation, TimeSeriesOperation,
/// };
/// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// let mut operation = TimeSeriesOperation::new("HeartRate");
/// operation.append(AppendOperation::new(chrono::Utc::now(), [72.0]).with_tag("watches/fitbit"));
/// store
///     .operations()
///     .send(TimeSeriesBatchOperation::new("users/1", operation))
///     .await?;
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone)]
pub struct TimeSeriesBatchOperation {
    document_id: String,
    operation: TimeSeriesOperation,
}

impl TimeSeriesBatchOperation {
    /// Port of `TimeSeriesBatchOperation(documentId, operation)`.
    pub fn new(document_id: impl Into<String>, operation: TimeSeriesOperation) -> Self {
        Self {
            document_id: document_id.into(),
            operation,
        }
    }
}

impl Operation for TimeSeriesBatchOperation {
    type Command = TimeSeriesBatchCommand;

    fn get_command(
        &self,
        _store: &DocumentStore,
        _conventions: &DocumentConventions,
        _cache: &HttpCache,
    ) -> Result<TimeSeriesBatchCommand> {
        TimeSeriesBatchCommand::new(self.document_id.clone(), &self.operation)
    }
}

/// `POST /databases/{db}/timeseries?docId=…` with the operation as its body (C#'s
/// `TimeSeriesBatchOperation.TimeSeriesBatchCommand`).
#[derive(Debug, Clone)]
pub struct TimeSeriesBatchCommand {
    document_id: String,
    body: RequestBody,
}

impl TimeSeriesBatchCommand {
    /// A command applying `operation` to a time series of `document_id`.
    pub fn new(document_id: impl Into<String>, operation: &TimeSeriesOperation) -> Result<Self> {
        Ok(Self {
            document_id: document_id.into(),
            body: RequestBody::json(operation)?,
        })
    }
}

impl RavenCommand for TimeSeriesBatchCommand {
    type Result = ();

    fn is_read_request(&self) -> bool {
        false
    }

    fn response_type(&self) -> ResponseType {
        ResponseType::Empty
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::post(format!(
            "{}/databases/{}/timeseries?docId={}",
            node.url,
            node.database,
            escape_data_string(&self.document_id)
        ))
        .with_body(self.body.clone()))
    }

    fn into_result(self) {}
}
