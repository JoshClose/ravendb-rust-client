//! Port of `Raven.Client/Documents/Operations/TimeSeries/GetMultipleTimeSeriesOperation.cs`.

use super::get_time_series::{Includes, ensure_not_empty};
use super::{TimeSeriesDetails, TimeSeriesRange};
use crate::documents::DocumentStore;
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::Operation;
use crate::exceptions::{Error, Result};
use crate::http::{HttpCache, RavenCommand, RavenRequest, ServerNode};
use crate::serde::format_date_time;
use crate::util::escape_data_string;
use std::fmt::Write;

/// Reads ranges of several time series of a document in one request. The result is `None`
/// when the document doesn't exist.
///
/// ```no_run
/// use ravendb_client::documents::operations::time_series::{
///     GetMultipleTimeSeriesOperation, TimeSeriesRange,
/// };
/// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// let operation = GetMultipleTimeSeriesOperation::new(
///     "users/1",
///     [TimeSeriesRange::new("HeartRate"), TimeSeriesRange::new("BloodPressure")],
/// )?;
/// if let Some(details) = store.operations().send(operation).await? {
///     println!("{} heart-rate ranges", details.values["HeartRate"].len());
/// }
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone)]
pub struct GetMultipleTimeSeriesOperation {
    command: GetMultipleTimeSeriesCommand,
}

impl GetMultipleTimeSeriesOperation {
    /// Port of `GetMultipleTimeSeriesOperation(docId, ranges)`. Fails if the document id is
    /// empty; sending fails if there are no ranges or one has no name (as in C#, when the
    /// request is built).
    pub fn new(
        document_id: impl Into<String>,
        ranges: impl IntoIterator<Item = TimeSeriesRange>,
    ) -> Result<Self> {
        let document_id = document_id.into();
        ensure_not_empty(&document_id, "docId")?;
        Ok(Self {
            command: GetMultipleTimeSeriesCommand::new(document_id, ranges),
        })
    }

    /// Port of `start`: how many entries to skip.
    pub fn start(mut self, start: i32) -> Self {
        self.command.start = start;
        self
    }

    /// Port of `pageSize`: how many entries to read at most (all by default).
    pub fn page_size(mut self, page_size: i32) -> Self {
        self.command.page_size = page_size;
        self
    }

    /// Port of `returnFullResults`: also read what each database contributed to the entries
    /// of incremental time series.
    pub fn return_full_results(mut self, return_full_results: bool) -> Self {
        self.command.return_full_results = return_full_results;
        self
    }

    /// Includes the document in each range's includes (in C#, only the session can ask).
    pub fn include_document(mut self) -> Self {
        self.command.includes.document = true;
        self
    }

    /// Includes the documents the entries' tags name in each range's includes (in C#, only
    /// the session can ask).
    pub fn include_tags(mut self) -> Self {
        self.command.includes.tags = true;
        self
    }
}

impl Operation for GetMultipleTimeSeriesOperation {
    type Command = GetMultipleTimeSeriesCommand;

    fn get_command(
        &self,
        _store: &DocumentStore,
        _conventions: &DocumentConventions,
        _cache: &HttpCache,
    ) -> Result<GetMultipleTimeSeriesCommand> {
        Ok(self.command.clone())
    }
}

/// `GET /databases/{db}/timeseries/ranges?docId=…&name=…&from=…&to=…` with one
/// `name`/`from`/`to` triple per range (C#'s
/// `GetMultipleTimeSeriesOperation.GetMultipleTimeSeriesCommand`).
#[derive(Debug, Clone)]
pub struct GetMultipleTimeSeriesCommand {
    document_id: String,
    ranges: Vec<TimeSeriesRange>,
    start: i32,
    page_size: i32,
    includes: Includes,
    return_full_results: bool,
    result: Option<TimeSeriesDetails>,
}

impl GetMultipleTimeSeriesCommand {
    /// A command reading `ranges` of `document_id`; use [`GetMultipleTimeSeriesOperation`]
    /// for the other options.
    pub fn new(
        document_id: impl Into<String>,
        ranges: impl IntoIterator<Item = TimeSeriesRange>,
    ) -> Self {
        Self {
            document_id: document_id.into(),
            ranges: ranges.into_iter().collect(),
            start: 0,
            page_size: i32::MAX,
            includes: Includes::default(),
            return_full_results: false,
            result: None,
        }
    }
}

impl RavenCommand for GetMultipleTimeSeriesCommand {
    type Result = Option<TimeSeriesDetails>;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        let mut url = format!(
            "{}/databases/{}/timeseries/ranges?docId={}",
            node.url,
            node.database,
            escape_data_string(&self.document_id)
        );
        if self.start > 0 {
            let _ = write!(url, "&start={}", self.start);
        }
        if self.page_size < i32::MAX {
            let _ = write!(url, "&pageSize={}", self.page_size);
        }
        for range in &self.ranges {
            if range.name.is_empty() {
                return Err(Error::invalid_operation(
                    "Missing 'Name' argument in 'TimeSeriesRange'. 'Name' cannot be null or empty",
                ));
            }
            let _ = write!(
                url,
                "&name={}&from={}&to={}",
                escape_data_string(&range.name),
                range
                    .from
                    .as_ref()
                    .map(format_date_time)
                    .unwrap_or_default(),
                range.to.as_ref().map(format_date_time).unwrap_or_default()
            );
        }
        if self.return_full_results {
            url.push_str("&full=True");
        }
        if self.ranges.is_empty() {
            return Err(Error::invalid_operation(
                "Argument 'ranges' cannot be null or empty",
            ));
        }
        self.includes.add_to(&mut url);
        Ok(RavenRequest::get(url))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = match response {
            Some(response) => Some(
                serde_json::from_slice(response)
                    .map_err(|e| Error::deserialization("the time-series details", e))?,
            ),
            None => None,
        };
        Ok(())
    }

    fn into_result(self) -> Option<TimeSeriesDetails> {
        self.result
    }
}
