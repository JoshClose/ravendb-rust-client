//! Port of `Raven.Client/Documents/Operations/Counters/CounterBatchOperation.cs`.

use super::{CounterBatch, CountersDetail};
use crate::documents::DocumentStore;
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::Operation;
use crate::exceptions::Result;
use crate::http::{HttpCache, RavenCommand, RavenRequest, RequestBody, ServerNode};

/// Runs a [`CounterBatch`]: increments, deletes and reads counters of several documents in
/// one request. The result holds the counters the batch read or changed (`None` if the
/// server sent no body).
///
/// ```no_run
/// # async fn example(store: &ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// use ravendb_client::documents::operations::counters::{
///     CounterBatch, CounterBatchOperation, CounterOperation, DocumentCountersOperation,
/// };
///
/// let batch = CounterBatch::new(vec![DocumentCountersOperation::new(
///     "users/1",
///     vec![CounterOperation::increment("likes", 1)],
/// )]);
/// store.operations().send(CounterBatchOperation::new(batch)).await?;
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone)]
pub struct CounterBatchOperation {
    counter_batch: CounterBatch,
}

impl CounterBatchOperation {
    /// Port of `CounterBatchOperation(counterBatch)`.
    pub fn new(counter_batch: CounterBatch) -> Self {
        Self { counter_batch }
    }
}

impl Operation for CounterBatchOperation {
    type Command = CounterBatchCommand;

    fn get_command(
        &self,
        _store: &DocumentStore,
        _conventions: &DocumentConventions,
        _cache: &HttpCache,
    ) -> Result<CounterBatchCommand> {
        CounterBatchCommand::new(&self.counter_batch)
    }
}

/// `POST /databases/{db}/counters` with the batch: the command of
/// [`CounterBatchOperation`].
#[derive(Debug, Clone)]
pub struct CounterBatchCommand {
    body: RequestBody,
    result: Option<CountersDetail>,
}

impl CounterBatchCommand {
    /// A command running `counter_batch`.
    pub fn new(counter_batch: &CounterBatch) -> Result<Self> {
        Ok(Self {
            body: RequestBody::json(counter_batch)?,
            result: None,
        })
    }
}

impl RavenCommand for CounterBatchCommand {
    type Result = Option<CountersDetail>;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(
            RavenRequest::post(format!("{}/databases/{}/counters", node.url, node.database))
                .with_body(self.body.clone()),
        )
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = parse_counters_detail(response)?;
        Ok(())
    }

    fn into_result(self) -> Self::Result {
        self.result
    }
}

/// `JsonDeserializationClient.CountersDetail`, keeping C#'s `null` result for no body.
pub(crate) fn parse_counters_detail(response: Option<&[u8]>) -> Result<Option<CountersDetail>> {
    response
        .map(|response| {
            serde_json::from_slice(response)
                .map_err(|e| crate::exceptions::Error::deserialization("the counters detail", e))
        })
        .transpose()
}
