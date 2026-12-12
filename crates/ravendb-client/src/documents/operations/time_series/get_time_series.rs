//! Port of `Raven.Client/Documents/Operations/TimeSeries/GetTimeSeriesOperation.cs`: the
//! plain `GetTimeSeriesOperation` and the typed `GetTimeSeriesOperation<TValues>`
//! ([`GetTimeSeriesOperation::typed`]).

use super::{TimeSeriesEntryType, TimeSeriesRangeResult, TypedTimeSeriesRangeResult};
use crate::documents::DocumentStore;
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::Operation;
use crate::exceptions::{Error, Result};
use crate::http::{HttpCache, RavenCommand, RavenRequest, ServerNode};
use crate::serde::format_date_time;
use crate::util::escape_data_string;
use chrono::{DateTime, Utc};
use std::fmt::Write;

/// Fails like C#'s `ArgumentNullException` for an empty argument.
pub(super) fn ensure_not_empty(value: &str, parameter: &str) -> Result<()> {
    if value.is_empty() {
        return Err(Error::invalid_argument(format!(
            "Value cannot be null. (Parameter '{parameter}')"
        )));
    }
    Ok(())
}

/// The include flags of the time-series reads (C#'s `ITimeSeriesIncludeBuilder`, which only
/// the session passes).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Includes {
    pub(super) document: bool,
    pub(super) tags: bool,
}

impl Includes {
    /// Port of `GetTimeSeriesCommand.AddIncludesToRequest`.
    pub(super) fn add_to(self, url: &mut String) {
        if self.document {
            url.push_str("&includeDocument=true");
        }
        if self.tags {
            url.push_str("&includeTags=true");
        }
    }
}

/// Reads the entries of one time series of a document, optionally between two timestamps
/// and a page at a time. The result is `None` when the document or the time series doesn't
/// exist.
///
/// ```no_run
/// use ravendb_client::documents::operations::time_series::GetTimeSeriesOperation;
/// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// let from = "2024-01-01T00:00:00Z".parse().unwrap();
/// let operation = GetTimeSeriesOperation::new("users/1", "HeartRate")?
///     .from(from)
///     .page_size(100);
/// if let Some(range) = store.operations().send(operation).await? {
///     for entry in &range.entries {
///         println!("{entry}");
///     }
/// }
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone)]
pub struct GetTimeSeriesOperation {
    command: GetTimeSeriesCommand,
}

impl GetTimeSeriesOperation {
    /// Port of `GetTimeSeriesOperation(docId, timeseries)`: every entry of `time_series`.
    /// Fails if either is empty.
    pub fn new(document_id: impl Into<String>, time_series: impl Into<String>) -> Result<Self> {
        let document_id = document_id.into();
        let time_series = time_series.into();
        ensure_not_empty(&document_id, "docId")?;
        ensure_not_empty(&time_series, "timeseries")?;
        Ok(Self {
            command: GetTimeSeriesCommand::new(document_id, time_series),
        })
    }

    /// Port of `from`: the first timestamp to read (inclusive).
    pub fn from(mut self, from: DateTime<Utc>) -> Self {
        self.command.from = Some(from);
        self
    }

    /// Port of `to`: the last timestamp to read (inclusive).
    pub fn to(mut self, to: DateTime<Utc>) -> Self {
        self.command.to = Some(to);
        self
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
    /// of an incremental time series ([`TimeSeriesEntry::node_values`](super::TimeSeriesEntry::node_values)).
    pub fn return_full_results(mut self, return_full_results: bool) -> Self {
        self.command.return_full_results = return_full_results;
        self
    }

    /// Includes the document in the result's
    /// [`includes`](TimeSeriesRangeResult::includes) (in C#, only the session can ask).
    pub fn include_document(mut self) -> Self {
        self.command.includes.document = true;
        self
    }

    /// Includes the documents the entries' tags name in the result's
    /// [`includes`](TimeSeriesRangeResult::includes) (in C#, only the session can ask).
    pub fn include_tags(mut self) -> Self {
        self.command.includes.tags = true;
        self
    }

    /// Port of `GetTimeSeriesOperation<TValues>`: the same read, with the entries as `E`
    /// ([`TypedTimeSeriesEntry<V>`](super::TypedTimeSeriesEntry) for a type implementing
    /// [`TimeSeriesValues`](super::TimeSeriesValues), or
    /// [`TimeSeriesRollupEntry<V>`](super::TimeSeriesRollupEntry) for a rollup series).
    ///
    /// ```no_run
    /// use ravendb_client::TimeSeriesValues;
    /// use ravendb_client::documents::operations::time_series::{
    ///     GetTimeSeriesOperation, TypedTimeSeriesEntry,
    /// };
    ///
    /// #[derive(Default, TimeSeriesValues)]
    /// struct HeartRate {
    ///     #[time_series_value(0)]
    ///     bpm: f64,
    /// }
    ///
    /// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
    /// let operation = GetTimeSeriesOperation::new("users/1", "HeartRate")?
    ///     .typed::<TypedTimeSeriesEntry<HeartRate>>();
    /// if let Some(range) = store.operations().send(operation).await? {
    ///     for entry in &range.entries {
    ///         println!("{}: {}", entry.timestamp, entry.value.bpm);
    ///     }
    /// }
    /// # Ok(())
    /// # }
    /// ```
    pub fn typed<E: TimeSeriesEntryType>(self) -> TypedGetTimeSeriesOperation<E> {
        TypedGetTimeSeriesOperation {
            command: self.command,
            _entry: std::marker::PhantomData,
        }
    }
}

/// Port of `GetTimeSeriesOperation<TValues>`: [`GetTimeSeriesOperation`] with the entries
/// read as `E`. Made by [`GetTimeSeriesOperation::typed`].
#[derive(Debug)]
pub struct TypedGetTimeSeriesOperation<E> {
    command: GetTimeSeriesCommand,
    _entry: std::marker::PhantomData<fn() -> E>,
}

impl<E> Clone for TypedGetTimeSeriesOperation<E> {
    fn clone(&self) -> Self {
        Self {
            command: self.command.clone(),
            _entry: std::marker::PhantomData,
        }
    }
}

impl<E: TimeSeriesEntryType + Send + 'static> Operation for TypedGetTimeSeriesOperation<E> {
    type Command = TypedGetTimeSeriesCommand<E>;

    fn get_command(
        &self,
        _store: &DocumentStore,
        _conventions: &DocumentConventions,
        _cache: &HttpCache,
    ) -> Result<TypedGetTimeSeriesCommand<E>> {
        Ok(TypedGetTimeSeriesCommand {
            command: self.command.clone(),
            result: None,
        })
    }
}

/// [`GetTimeSeriesCommand`] with the entries read as `E` (the command of
/// [`TypedGetTimeSeriesOperation`]).
#[derive(Debug)]
pub struct TypedGetTimeSeriesCommand<E> {
    command: GetTimeSeriesCommand,
    result: Option<TypedTimeSeriesRangeResult<E>>,
}

impl<E: TimeSeriesEntryType + Send> RavenCommand for TypedGetTimeSeriesCommand<E> {
    type Result = Option<TypedTimeSeriesRangeResult<E>>;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        self.command.create_request(node)
    }

    fn set_response(&mut self, response: Option<&[u8]>, from_cache: bool) -> Result<()> {
        self.command.set_response(response, from_cache)?;
        self.result = self
            .command
            .result
            .take()
            .map(TypedTimeSeriesRangeResult::from_untyped)
            .transpose()?;
        Ok(())
    }

    fn into_result(self) -> Self::Result {
        self.result
    }
}

impl Operation for GetTimeSeriesOperation {
    type Command = GetTimeSeriesCommand;

    fn get_command(
        &self,
        _store: &DocumentStore,
        _conventions: &DocumentConventions,
        _cache: &HttpCache,
    ) -> Result<GetTimeSeriesCommand> {
        Ok(self.command.clone())
    }
}

/// `GET /databases/{db}/timeseries?docId=…&name=…` (C#'s
/// `GetTimeSeriesOperation<TValues>.GetTimeSeriesCommand`).
#[derive(Debug, Clone)]
pub struct GetTimeSeriesCommand {
    document_id: String,
    name: String,
    from: Option<DateTime<Utc>>,
    to: Option<DateTime<Utc>>,
    start: i32,
    page_size: i32,
    includes: Includes,
    return_full_results: bool,
    result: Option<TimeSeriesRangeResult>,
}

impl GetTimeSeriesCommand {
    /// A command reading every entry of the time series `name` of `document_id`; use
    /// [`GetTimeSeriesOperation`] for the other options.
    pub fn new(document_id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            document_id: document_id.into(),
            name: name.into(),
            from: None,
            to: None,
            start: 0,
            page_size: i32::MAX,
            includes: Includes::default(),
            return_full_results: false,
            result: None,
        }
    }
}

impl RavenCommand for GetTimeSeriesCommand {
    type Result = Option<TimeSeriesRangeResult>;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        let mut url = format!(
            "{}/databases/{}/timeseries?docId={}",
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
        let _ = write!(url, "&name={}", escape_data_string(&self.name));
        if let Some(from) = &self.from {
            let _ = write!(url, "&from={}", format_date_time(from));
        }
        if let Some(to) = &self.to {
            let _ = write!(url, "&to={}", format_date_time(to));
        }
        self.includes.add_to(&mut url);
        if self.return_full_results {
            // C# appends the bool itself: "True".
            url.push_str("&full=True");
        }
        Ok(RavenRequest::get(url))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = match response {
            Some(response) => Some(
                serde_json::from_slice(response)
                    .map_err(|e| Error::deserialization("the time-series range", e))?,
            ),
            None => None,
        };
        Ok(())
    }

    fn into_result(self) -> Option<TimeSeriesRangeResult> {
        self.result
    }
}
