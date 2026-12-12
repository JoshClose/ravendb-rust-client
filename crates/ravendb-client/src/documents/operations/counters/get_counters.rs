//! Port of `Raven.Client/Documents/Operations/Counters/GetCountersOperation.cs`.

use super::counter_batch_operation::parse_counters_detail;
use super::{CounterBatch, CounterOperation, CountersDetail, DocumentCountersOperation};
use crate::documents::DocumentStore;
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::Operation;
use crate::exceptions::Result;
use crate::http::{HttpCache, RavenCommand, RavenRequest, RequestBody, ServerNode};
use crate::util::escape_data_string;
use std::collections::HashSet;

/// Reads counters of a document: all of them, one, or several by name.
///
/// ```no_run
/// # async fn example(store: &ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// use ravendb_client::documents::operations::counters::GetCountersOperation;
///
/// let all = store.operations().send(GetCountersOperation::all("users/1")).await?;
/// let some = store
///     .operations()
///     .send(GetCountersOperation::new("users/1", ["likes", "dislikes"]).return_full_results(true))
///     .await?;
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone)]
pub struct GetCountersOperation {
    document_id: String,
    counters: Vec<String>,
    return_full_results: bool,
}

impl GetCountersOperation {
    /// Port of `GetCountersOperation(docId, counters)`: the named counters of `document_id`.
    /// A counter that doesn't exist comes back as `None`.
    pub fn new<I, S>(document_id: impl Into<String>, counters: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            document_id: document_id.into(),
            counters: counters.into_iter().map(Into::into).collect(),
            return_full_results: false,
        }
    }

    /// Port of `GetCountersOperation(docId, counter)`: one counter.
    pub fn single(document_id: impl Into<String>, counter: impl Into<String>) -> Self {
        Self::new(document_id, [counter.into()])
    }

    /// Port of `GetCountersOperation(docId)`: every counter of the document.
    pub fn all(document_id: impl Into<String>) -> Self {
        Self::new(document_id, Vec::<String>::new())
    }

    /// Port of `returnFullResults`: include each counter's value on every node
    /// ([`CounterDetail::counter_values`](super::CounterDetail::counter_values)).
    pub fn return_full_results(mut self, value: bool) -> Self {
        self.return_full_results = value;
        self
    }
}

impl Operation for GetCountersOperation {
    type Command = GetCounterValuesCommand;

    fn get_command(
        &self,
        _store: &DocumentStore,
        _conventions: &DocumentConventions,
        _cache: &HttpCache,
    ) -> Result<GetCounterValuesCommand> {
        Ok(GetCounterValuesCommand::new(
            self.document_id.clone(),
            self.counters.clone(),
            self.return_full_results,
        ))
    }
}

/// `GET /databases/{db}/counters?docId=…&counter=…&full=True`, or a `POST` with a
/// [`CounterBatch`] of `Get` operations when the names are too long for a URL: the command
/// of [`GetCountersOperation`].
#[derive(Debug, Clone)]
pub struct GetCounterValuesCommand {
    document_id: String,
    counters: Vec<String>,
    return_full_results: bool,
    result: Option<CountersDetail>,
}

impl GetCounterValuesCommand {
    /// A command reading `counters` of `document_id` (every counter when `counters` is
    /// empty).
    pub fn new(
        document_id: impl Into<String>,
        counters: Vec<String>,
        return_full_results: bool,
    ) -> Self {
        Self {
            document_id: document_id.into(),
            counters,
            return_full_results,
            result: None,
        }
    }

    /// Port of `GetOrderedUniqueNames`: the names without duplicates, in order, and the sum
    /// of their lengths (in UTF-16 code units, as C# counts).
    fn ordered_unique_names(&self) -> (Vec<&str>, usize) {
        let mut seen = HashSet::new();
        let mut names = Vec::new();
        let mut sum = 0;
        for counter in &self.counters {
            if seen.insert(counter.as_str()) {
                names.push(counter.as_str());
                sum += counter.encode_utf16().count();
            }
        }
        (names, sum)
    }
}

impl RavenCommand for GetCounterValuesCommand {
    type Result = Option<CountersDetail>;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        let mut url = format!(
            "{}/databases/{}/counters?docId={}",
            node.url,
            node.database,
            escape_data_string(&self.document_id)
        );
        let mut body = None;
        match self.counters.as_slice() {
            [] => {}
            [counter] => {
                url.push_str("&counter=");
                url.push_str(&escape_data_string(counter));
            }
            _ => {
                let (names, sum) = self.ordered_unique_names();
                // Too long for a URL: C# drops to POST (no HTTP cache), with the full results
                // flag in the body.
                if sum < 1024 {
                    for name in names {
                        url.push_str("&counter=");
                        url.push_str(&escape_data_string(name));
                    }
                } else {
                    let batch = CounterBatch {
                        reply_with_all_nodes_values: self.return_full_results,
                        documents: vec![DocumentCountersOperation::new(
                            self.document_id.clone(),
                            names.into_iter().map(CounterOperation::get).collect(),
                        )],
                        from_etl: false,
                    };
                    body = Some(RequestBody::json(&batch)?);
                }
            }
        }
        match body {
            Some(body) => Ok(RavenRequest::post(url).with_body(body)),
            None => {
                if self.return_full_results {
                    url.push_str("&full=True");
                }
                Ok(RavenRequest::get(url))
            }
        }
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = parse_counters_detail(response)?;
        Ok(())
    }

    fn into_result(self) -> Self::Result {
        self.result
    }
}
