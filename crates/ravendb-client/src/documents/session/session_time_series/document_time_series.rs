//! Port of `SessionTimeSeriesBase.cs` and the untyped `AsyncSessionDocumentTimeSeries`
//! (`IAsyncSessionDocumentTimeSeries`, `IAsyncSessionDocumentIncrementalTimeSeries`), with the
//! read path (`GetAsync`, `GetTimeSeriesAndIncludes`, `ServeFromCache`) shared by the typed
//! handles.

use super::cache::{self, CacheLookup};
use super::stream::stream_method;
use super::{validate_incremental_time_series_name, validate_time_series_name};
use crate::constants::documents::metadata;
use crate::documents::commands::batches::{
    CommandType, IncrementalTimeSeriesBatchCommandData, TimeSeriesBatchCommandData,
};
use crate::documents::operations::Operation;
use crate::documents::operations::time_series::{
    AppendOperation, DeleteOperation, GetMultipleTimeSeriesOperation, GetTimeSeriesOperation,
    IncrementOperation, TimeSeriesEntry, TimeSeriesEntryType, TimeSeriesRangeResult,
    date_time_max_value, date_time_min_value,
};
use crate::documents::session::in_memory_document_session_operations::{DeferredCommand, id_key};
use crate::documents::session::{AdvancedSessionOperations, Doc, DocumentSession};
use crate::exceptions::{Error, Result};
use crate::http::RavenCommand;
use chrono::{DateTime, Utc};
use futures_util::future::BoxFuture;
use serde_json::Value;
use std::fmt;
use std::future::IntoFuture;
use std::marker::PhantomData;
use std::sync::Arc;

/// Port of `SessionTimeSeriesBase`: one time series of one document, in a session. The
/// handles wrap it.
pub(crate) struct TimeSeriesHandle<'s> {
    pub(crate) session: &'s mut AdvancedSessionOperations,
    pub(crate) document_id: String,
    pub(crate) name: String,
}

impl fmt::Debug for TimeSeriesHandle<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TimeSeries")
            .field("document_id", &self.document_id)
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

fn argument_null(parameter: &str) -> Error {
    Error::invalid_argument(format!("Value cannot be null. (Parameter '{parameter}')"))
}

impl<'s> TimeSeriesHandle<'s> {
    /// Port of `SessionTimeSeriesBase(session, documentId, name)`.
    pub(crate) fn for_id(
        session: &'s mut AdvancedSessionOperations,
        document_id: String,
        name: String,
    ) -> Result<Self> {
        if document_id.trim().is_empty() {
            return Err(argument_null("documentId"));
        }
        if name.trim().is_empty() {
            return Err(argument_null("name"));
        }
        Ok(Self {
            session,
            document_id,
            name,
        })
    }

    /// Port of `SessionTimeSeriesBase(session, entity, name)`: the entity must be tracked.
    pub(crate) fn for_entity<T>(
        session: &'s mut AdvancedSessionOperations,
        doc: &Doc<T>,
        name: String,
    ) -> Result<Self> {
        let Some(info) = session.documents_by_entity.get(&doc.key()) else {
            return Err(Error::invalid_argument(
                "entity is not associated with the session, cannot perform timeseries \
                 operations on it. Use documentId instead or track the entity in the session.",
            ));
        };
        if name.trim().is_empty() {
            return Err(argument_null("name"));
        }
        let document_id = info.id.clone();
        Ok(Self {
            session,
            document_id,
            name,
        })
    }

    /// C#'s `ThrowDocumentAlreadyDeletedInSession` check.
    fn assert_not_deleted(&self) -> Result<()> {
        if self
            .session
            .info_by_id(&self.document_id)
            .is_some_and(|info| info.deleted)
        {
            return Err(Error::invalid_operation(format!(
                "Can't modify timeseries {} of document {}, the document was already deleted \
                 in this session.",
                self.name, self.document_id
            )));
        }
        Ok(())
    }

    /// The deferred time-series command of this series, if there is one.
    fn deferred(&mut self, command_type: CommandType) -> Option<&mut DeferredCommand> {
        let key = (
            self.document_id.clone(),
            command_type,
            Some(self.name.clone()),
        );
        let index = *self.session.deferred_commands_dictionary.get(&key)?;
        self.session.deferred_commands.get_mut(index)
    }

    /// Port of `Append(timestamp, values, tag)`: joins the deferred command of the series, or
    /// defers one.
    pub(crate) fn append(
        &mut self,
        timestamp: DateTime<Utc>,
        values: Vec<f64>,
        tag: Option<String>,
    ) -> Result<()> {
        self.assert_not_deleted()?;
        let mut operation = AppendOperation::new(timestamp, values);
        operation.tag = tag;
        if let Some(DeferredCommand::TimeSeries(command)) = self.deferred(CommandType::TimeSeries) {
            command.time_series_mut().append(operation);
            return Ok(());
        }
        let command = TimeSeriesBatchCommandData::new(
            self.document_id.clone(),
            self.name.clone(),
            vec![operation],
            Vec::new(),
        )?;
        self.session
            .defer_command(DeferredCommand::TimeSeries(command));
        Ok(())
    }

    /// Port of `Delete(from, to)`: also drops the cached ranges the deletion covers.
    pub(crate) fn delete(
        &mut self,
        from: Option<DateTime<Utc>>,
        to: Option<DateTime<Utc>>,
    ) -> Result<()> {
        self.assert_not_deleted()?;
        let operation = DeleteOperation::new(from, to);
        if let Some(DeferredCommand::TimeSeries(command)) = self.deferred(CommandType::TimeSeries) {
            command.time_series_mut().delete(operation);
        } else {
            let command = TimeSeriesBatchCommandData::new(
                self.document_id.clone(),
                self.name.clone(),
                Vec::new(),
                vec![operation],
            )?;
            self.session
                .defer_command(DeferredCommand::TimeSeries(command));
        }
        self.remove_from_cache_if_needed(from, to);
        Ok(())
    }

    /// Port of `RemoveFromCacheIfNeeded`.
    fn remove_from_cache_if_needed(
        &mut self,
        from: Option<DateTime<Utc>>,
        to: Option<DateTime<Utc>>,
    ) {
        let Some(cache) = self
            .session
            .time_series_by_doc_id
            .get_mut(&id_key(&self.document_id))
        else {
            return;
        };
        if from.is_none() && to.is_none() {
            cache.remove(&self.name);
            return;
        }
        if let Some(ranges) = cache.existing_ranges_mut(&self.name) {
            let from = from.unwrap_or_else(date_time_min_value);
            let to = to.unwrap_or_else(date_time_max_value);
            ranges.retain(|range| !(range.from <= from && range.to >= to));
        }
    }

    /// Port of `Increment(timestamp, values)`.
    pub(crate) fn increment(&mut self, timestamp: DateTime<Utc>, values: Vec<f64>) -> Result<()> {
        self.assert_not_deleted()?;
        let operation = IncrementOperation::new(timestamp, values);
        if let Some(DeferredCommand::IncrementalTimeSeries(command)) =
            self.deferred(CommandType::TimeSeriesWithIncrements)
        {
            return command.time_series_mut().increment(operation);
        }
        let command = IncrementalTimeSeriesBatchCommandData::new(
            self.document_id.clone(),
            self.name.clone(),
            vec![operation],
        )?;
        self.session
            .defer_command(DeferredCommand::IncrementalTimeSeries(command));
        Ok(())
    }

    /// Port of `GetAsync(from, to, includes, start, pageSize)`: from the cache when it has
    /// the range, otherwise from the server (only the missing parts when the cache has some).
    pub(crate) async fn get(
        &mut self,
        request: GetRequest,
    ) -> Result<Option<Vec<TimeSeriesEntry>>> {
        let ranges = self
            .session
            .time_series_by_doc_id
            .get(&id_key(&self.document_id))
            .and_then(|cache| cache.ranges(&self.name));
        if cache::not_in_cache(ranges, request.from, request.to) {
            return self.get_time_series_and_includes(&request).await;
        }
        let entries = self.serve_from_cache(&request).await?;
        let page_size = usize::try_from(request.page_size).unwrap_or(0);
        Ok(entries.map(|entries| entries.into_iter().take(page_size).collect()))
    }

    /// Sends a read with the session's info.
    async fn send<O: Operation>(
        &self,
        operation: O,
    ) -> Result<<O::Command as RavenCommand>::Result> {
        let executor = Arc::clone(&self.session.request_executor);
        let mut command = operation.get_command(
            &self.session.store,
            &self.session.conventions,
            executor.cache(),
        )?;
        executor
            .execute(&mut command, Some(&self.session.session_info))
            .await?;
        Ok(command.into_result())
    }

    /// Port of `HandleIncludes`: tracks the documents a read included.
    fn handle_includes(&mut self, range: &mut TimeSeriesRangeResult) {
        if let Some(Value::Object(includes)) = range.includes.take() {
            self.session.register_includes(&includes);
        }
    }

    /// Port of `GetTimeSeriesAndIncludes`.
    async fn get_time_series_and_includes(
        &mut self,
        request: &GetRequest,
    ) -> Result<Option<Vec<TimeSeriesEntry>>> {
        if request.page_size == 0 {
            return Ok(Some(Vec::new()));
        }
        if let Some(info) = self.session.info_by_id(&self.document_id)
            && let Some(Value::Array(names)) = info.metadata.get(metadata::TIME_SERIES)
            && !names
                .iter()
                .filter_map(Value::as_str)
                .any(|name| eq_ignore_case(name, &self.name))
        {
            // the document is loaded in the session, but the metadata says that there is no
            // such time series
            return Ok(Some(Vec::new()));
        }

        self.session.increment_request_count()?;
        let mut operation = GetTimeSeriesOperation::new(&self.document_id, &self.name)?
            .start(request.start)
            .page_size(request.page_size);
        if let Some(from) = request.from {
            operation = operation.from(from);
        }
        if let Some(to) = request.to {
            operation = operation.to(to);
        }
        if request.include_document {
            operation = operation.include_document();
        }
        if request.include_tags {
            operation = operation.include_tags();
        }
        let Some(mut range) = self.send(operation).await? else {
            return Ok(None);
        };
        if self.session.no_tracking {
            return Ok(Some(range.entries));
        }
        self.handle_includes(&mut range);
        let entries = range.entries.clone();
        let ranges = self
            .session
            .time_series_by_doc_id
            .entry(id_key(&self.document_id))
            .or_default()
            .ranges_mut(&self.name);
        let index = match ranges.first() {
            Some(first) if request.to.is_some_and(|to| first.from > to) => 0,
            _ => ranges.len(),
        };
        ranges.insert(index, range);
        Ok(Some(entries))
    }

    /// Port of `ServeFromCache`.
    async fn serve_from_cache(
        &mut self,
        request: &GetRequest,
    ) -> Result<Option<Vec<TimeSeriesEntry>>> {
        let from = request.from.unwrap_or_else(date_time_min_value);
        let to = request.to.unwrap_or_else(date_time_max_value);
        let key = id_key(&self.document_id);
        let lookup = match self
            .session
            .time_series_by_doc_id
            .get(&key)
            .and_then(|cache| cache.ranges(&self.name))
        {
            Some(ranges) => cache::lookup(
                &self.name,
                ranges,
                from,
                to,
                request.start,
                request.page_size,
            ),
            None => return Ok(Some(Vec::new())),
        };
        let (from_index, to_index, missing) = match lookup {
            CacheLookup::Hit(entries) => return Ok(Some(entries)),
            CacheLookup::Partial {
                from_index,
                to_index,
                missing,
            } => (from_index, to_index, missing),
        };

        self.session.increment_request_count()?;
        let mut operation = GetMultipleTimeSeriesOperation::new(&self.document_id, missing)?
            .start(request.start)
            .page_size(request.page_size);
        if request.include_document {
            operation = operation.include_document();
        }
        if request.include_tags {
            operation = operation.include_tags();
        }
        let Some(mut details) = self.send(operation).await? else {
            return Ok(None);
        };
        let name_key = details
            .values
            .keys()
            .find(|name| eq_ignore_case(name, &self.name))
            .cloned();
        let mut from_server = name_key
            .and_then(|name| details.values.remove(&name))
            .unwrap_or_default();
        for range in &mut from_server {
            self.handle_includes(range);
        }

        let tracking = !self.session.no_tracking;
        let Some(ranges) = self
            .session
            .time_series_by_doc_id
            .get_mut(&key)
            .and_then(|cache| cache.existing_ranges_mut(&self.name))
        else {
            return Ok(Some(Vec::new()));
        };
        let (merged, result) =
            cache::merge_ranges_with_results(from, to, ranges, from_index, to_index, &from_server);
        let bounds = from_server
            .iter()
            .map(|range| range.from)
            .min()
            .zip(from_server.iter().map(|range| range.to).max());
        if tracking && let Some((from, to)) = bounds {
            cache::add_merged(from, to, from_index, to_index, ranges, merged);
        }
        Ok(Some(result))
    }
}

/// C#'s `StringComparison.OrdinalIgnoreCase`, near enough.
fn eq_ignore_case(a: &str, b: &str) -> bool {
    a == b || a.to_lowercase() == b.to_lowercase()
}

/// The arguments of a read (C#'s `GetAsync` parameters).
#[derive(Debug, Clone)]
pub(crate) struct GetRequest {
    pub(crate) from: Option<DateTime<Utc>>,
    pub(crate) to: Option<DateTime<Utc>>,
    pub(crate) start: i32,
    pub(crate) page_size: i32,
    pub(crate) include_document: bool,
    pub(crate) include_tags: bool,
}

impl Default for GetRequest {
    fn default() -> Self {
        Self {
            from: None,
            to: None,
            start: 0,
            page_size: i32::MAX,
            include_document: false,
            include_tags: false,
        }
    }
}

/// A read of a time series in a session: `get()` on a time-series handle. Await it for the
/// entries (`None` when the document or the time series doesn't exist), as `E`:
/// [`TimeSeriesEntry`], or the typed entries of the typed handles.
///
/// Port of `GetAsync(from, to, [includes,] start, pageSize)`. Reads of ranges the session has
/// read (or included) before need no request.
#[must_use = "a read does nothing until it is awaited"]
pub struct TimeSeriesGetBuilder<'h, 's, E> {
    handle: &'h mut TimeSeriesHandle<'s>,
    request: GetRequest,
    _entry: PhantomData<fn() -> E>,
}

impl<'h, 's, E> TimeSeriesGetBuilder<'h, 's, E> {
    pub(crate) fn new(handle: &'h mut TimeSeriesHandle<'s>) -> Self {
        Self {
            handle,
            request: GetRequest::default(),
            _entry: PhantomData,
        }
    }

    /// Port of `from`: the first timestamp to read (inclusive; the first entry by default).
    pub fn from(mut self, from: DateTime<Utc>) -> Self {
        self.request.from = Some(from);
        self
    }

    /// Port of `to`: the last timestamp to read (inclusive; the last entry by default).
    pub fn to(mut self, to: DateTime<Utc>) -> Self {
        self.request.to = Some(to);
        self
    }

    /// Port of `start`: how many entries to skip.
    pub fn start(mut self, start: i32) -> Self {
        self.request.start = start;
        self
    }

    /// Port of `pageSize`: how many entries to read at most (all by default).
    pub fn page_size(mut self, page_size: i32) -> Self {
        self.request.page_size = page_size;
        self
    }
}

impl TimeSeriesGetBuilder<'_, '_, TimeSeriesEntry> {
    /// Port of `ITimeSeriesIncludeBuilder.IncludeDocument`: also loads the document into the
    /// session, in the same request.
    pub fn include_document(mut self) -> Self {
        self.request.include_document = true;
        self
    }

    /// Port of `ITimeSeriesIncludeBuilder.IncludeTags`: also loads the documents whose ids
    /// are the tags of the entries read, in the same request.
    pub fn include_tags(mut self) -> Self {
        self.request.include_tags = true;
        self
    }
}

impl<E> fmt::Debug for TimeSeriesGetBuilder<'_, '_, E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TimeSeriesGetBuilder")
            .field("time_series", &self.handle)
            .field("request", &self.request)
            .finish()
    }
}

impl<'h, 's, E: TimeSeriesEntryType + Send + 'h> IntoFuture for TimeSeriesGetBuilder<'h, 's, E> {
    type Output = Result<Option<Vec<E>>>;
    type IntoFuture = BoxFuture<'h, Self::Output>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let TimeSeriesGetBuilder {
                handle, request, ..
            } = self;
            let Some(entries) = handle.get(request).await? else {
                return Ok(None);
            };
            entries
                .into_iter()
                .map(E::from_entry)
                .collect::<Result<Vec<E>>>()
                .map(Some)
        })
    }
}

/// The delete methods every time-series handle has (C#'s
/// `ISessionDocumentDeleteTimeSeriesBase`).
macro_rules! delete_methods {
    () => {
        /// Port of `Delete(at)`: deletes the entry at `at` on the next `save_changes`.
        pub fn delete_at(&mut self, at: chrono::DateTime<chrono::Utc>) -> $crate::Result<()> {
            self.inner.delete(Some(at), Some(at))
        }

        /// Port of `Delete(from, to)`: deletes the entries between `from` and `to`
        /// (inclusive; `None` is open-ended) on the next `save_changes`.
        pub fn delete_range(
            &mut self,
            from: Option<chrono::DateTime<chrono::Utc>>,
            to: Option<chrono::DateTime<chrono::Utc>>,
        ) -> $crate::Result<()> {
            self.inner.delete(from, to)
        }

        /// Port of `Delete()`: deletes every entry (and so the time series) on the next
        /// `save_changes`.
        pub fn delete_all(&mut self) -> $crate::Result<()> {
            self.inner.delete(None, None)
        }

        /// The document the time series belongs to.
        pub fn document_id(&self) -> &str {
            &self.inner.document_id
        }

        /// The name of the time series.
        pub fn name(&self) -> &str {
            &self.inner.name
        }
    };
}
pub(crate) use delete_methods;

/// Port of `IAsyncSessionDocumentTimeSeries`: a time series of a document, in a session.
/// [`DocumentSession::time_series_for`] makes one.
///
/// Appends and deletes are sent by the next `save_changes`, in one command per time series;
/// reads go to the server (or the session's cache) when awaited.
///
/// ```no_run
/// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// let at = "2024-01-01T08:00:00Z".parse().unwrap();
/// let mut session = store.open_session()?;
/// session
///     .time_series_for("users/1", "HeartRate")?
///     .append_with_tag(at, [72.0], "watches/fitbit")?;
/// session.save_changes().await?;
///
/// let mut session = store.open_session()?;
/// let mut heart_rate = session.time_series_for("users/1", "HeartRate")?;
/// let entries = heart_rate.get().from(at).await?.unwrap_or_default();
/// assert_eq!(entries[0].values, [72.0]);
/// # Ok(())
/// # }
/// ```
#[derive(Debug)]
pub struct SessionDocumentTimeSeries<'s> {
    pub(crate) inner: TimeSeriesHandle<'s>,
}

impl<'s> SessionDocumentTimeSeries<'s> {
    /// Port of `Append(timestamp, values)`: adds an entry (or replaces the entry at
    /// `timestamp`) on the next `save_changes`. Fails if the session deleted the document.
    pub fn append(&mut self, timestamp: DateTime<Utc>, values: impl Into<Vec<f64>>) -> Result<()> {
        self.inner.append(timestamp, values.into(), None)
    }

    /// Port of `Append(timestamp, values, tag)`: [`append`](Self::append) with a tag.
    pub fn append_with_tag(
        &mut self,
        timestamp: DateTime<Utc>,
        values: impl Into<Vec<f64>>,
        tag: impl Into<String>,
    ) -> Result<()> {
        self.inner
            .append(timestamp, values.into(), Some(tag.into()))
    }

    delete_methods!();

    /// Port of `GetAsync`: reads the entries; set the range, paging and includes on the
    /// builder, then await it.
    pub fn get(&mut self) -> TimeSeriesGetBuilder<'_, 's, TimeSeriesEntry> {
        TimeSeriesGetBuilder::new(&mut self.inner)
    }

    stream_method!(TimeSeriesEntry, "[`TimeSeriesEntry`]s,");
}

/// Port of `IAsyncSessionDocumentIncrementalTimeSeries`: an incremental time series
/// (`INC:` name) of a document, in a session.
/// [`DocumentSession::incremental_time_series_for`] makes one.
///
/// ```no_run
/// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// let mut session = store.open_session()?;
/// let mut downloads = session.incremental_time_series_for("users/1", "INC:Downloads")?;
/// downloads.increment_now([1.0])?;
/// session.save_changes().await?;
/// # Ok(())
/// # }
/// ```
#[derive(Debug)]
pub struct SessionDocumentIncrementalTimeSeries<'s> {
    pub(crate) inner: TimeSeriesHandle<'s>,
}

impl<'s> SessionDocumentIncrementalTimeSeries<'s> {
    /// Port of `Increment(timestamp, values)`: adds `values` to the entry at `timestamp`
    /// (creating it) on the next `save_changes`.
    pub fn increment(
        &mut self,
        timestamp: DateTime<Utc>,
        values: impl Into<Vec<f64>>,
    ) -> Result<()> {
        self.inner.increment(timestamp, values.into())
    }

    /// Port of `Increment(values)`: [`increment`](Self::increment) at the current time.
    pub fn increment_now(&mut self, values: impl Into<Vec<f64>>) -> Result<()> {
        self.inner.increment(Utc::now(), values.into())
    }

    delete_methods!();

    /// Port of `GetAsync`: reads the entries; set the range, paging and includes on the
    /// builder, then await it.
    pub fn get(&mut self) -> TimeSeriesGetBuilder<'_, 's, TimeSeriesEntry> {
        TimeSeriesGetBuilder::new(&mut self.inner)
    }

    stream_method!(TimeSeriesEntry, "[`TimeSeriesEntry`]s,");
}

impl DocumentSession {
    /// Port of `TimeSeriesFor(documentId, name)`: the time series `name` of a document, to
    /// append to, delete from and read. The document doesn't have to be loaded. Fails for an
    /// empty name or one starting with `INC:` (incremental time series have
    /// [`incremental_time_series_for`](Self::incremental_time_series_for)).
    pub fn time_series_for(
        &mut self,
        document_id: impl Into<String>,
        name: impl Into<String>,
    ) -> Result<SessionDocumentTimeSeries<'_>> {
        let name = name.into();
        validate_time_series_name(&name)?;
        Ok(SessionDocumentTimeSeries {
            inner: TimeSeriesHandle::for_id(&mut self.advanced, document_id.into(), name)?,
        })
    }

    /// Port of `TimeSeriesFor(entity, name)`: [`time_series_for`](Self::time_series_for)
    /// for a tracked entity's document.
    pub fn time_series_for_entity<T>(
        &mut self,
        doc: &Doc<T>,
        name: impl Into<String>,
    ) -> Result<SessionDocumentTimeSeries<'_>> {
        let name = name.into();
        validate_time_series_name(&name)?;
        Ok(SessionDocumentTimeSeries {
            inner: TimeSeriesHandle::for_entity(&mut self.advanced, doc, name)?,
        })
    }

    /// Port of `IncrementalTimeSeriesFor(documentId, name)`: the incremental time series
    /// `name` (which must start with `INC:`) of a document.
    pub fn incremental_time_series_for(
        &mut self,
        document_id: impl Into<String>,
        name: impl Into<String>,
    ) -> Result<SessionDocumentIncrementalTimeSeries<'_>> {
        let name = name.into();
        validate_incremental_time_series_name(&name)?;
        Ok(SessionDocumentIncrementalTimeSeries {
            inner: TimeSeriesHandle::for_id(&mut self.advanced, document_id.into(), name)?,
        })
    }

    /// Port of `IncrementalTimeSeriesFor(entity, name)`.
    pub fn incremental_time_series_for_entity<T>(
        &mut self,
        doc: &Doc<T>,
        name: impl Into<String>,
    ) -> Result<SessionDocumentIncrementalTimeSeries<'_>> {
        let name = name.into();
        validate_incremental_time_series_name(&name)?;
        Ok(SessionDocumentIncrementalTimeSeries {
            inner: TimeSeriesHandle::for_entity(&mut self.advanced, doc, name)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::documents::DocumentStore;
    use crate::documents::operations::time_series::{TimeSeriesValues, TypedTimeSeriesEntry};
    use chrono::{TimeZone, Utc};

    #[derive(serde::Serialize, serde::Deserialize, crate::Document)]
    struct User {
        #[serde(default)]
        id: Option<String>,
    }

    #[derive(Debug, Default, crate::TimeSeriesValues)]
    struct HeartRate {
        #[time_series_value(0)]
        bpm: f64,
    }

    fn store() -> DocumentStore {
        DocumentStore::builder()
            .urls(["http://127.0.0.1:1"])
            .database("db")
            .initialize()
            .expect("store")
    }

    fn assert_send<T: Send>(_: &T) {}

    #[test]
    fn appends_and_deletes_of_one_series_share_a_command() {
        let store = store();
        let mut session = store.open_session().expect("session");
        let at = Utc.with_ymd_and_hms(2024, 1, 1, 0, 0, 0).unwrap();
        {
            let mut ts = session.time_series_for("users/1", "HeartRate").unwrap();
            ts.append(at, [60.0]).unwrap();
            ts.append_with_tag(at + chrono::Duration::minutes(1), [61.0], "watch")
                .unwrap();
            ts.delete_at(at + chrono::Duration::minutes(5)).unwrap();
        }
        session
            .time_series_for("users/1", "HeartRate")
            .unwrap()
            .append(at + chrono::Duration::minutes(2), [62.0])
            .unwrap();
        session
            .time_series_for("users/1", "Other")
            .unwrap()
            .append(at, [1.0])
            .unwrap();
        session
            .incremental_time_series_for("users/1", "INC:Downloads")
            .unwrap()
            .increment(at, [1.0])
            .unwrap();
        session
            .incremental_time_series_for("users/1", "INC:Downloads")
            .unwrap()
            .increment(at, [2.0])
            .unwrap();
        assert_eq!(session.advanced().deferred_commands_count(), 3);
        let json = format!("{:?}", session.advanced.deferred_commands);
        assert!(json.contains("HeartRate"), "{json}");
    }

    #[test]
    fn handles_check_their_arguments() {
        let store = store();
        let mut session = store.open_session().expect("session");
        assert!(session.time_series_for("users/1", "").is_err());
        assert!(session.time_series_for("users/1", " ").is_err());
        assert!(session.time_series_for(" ", "HeartRate").is_err());
        assert!(session.time_series_for("users/1", "INC:Downloads").is_err());
        assert!(
            session
                .incremental_time_series_for("users/1", "Downloads")
                .is_err()
        );

        // the typed name defaults to the collection name of the values type
        let ts = session
            .typed_time_series_for::<HeartRate>("users/1", None)
            .unwrap();
        assert_eq!(ts.name(), "HeartRates");
        let ts = session
            .time_series_rollup_for::<HeartRate>("users/1", "ByHour", None)
            .unwrap();
        assert_eq!(ts.name(), "HeartRates@ByHour");
        let ts = session
            .time_series_rollup_for::<HeartRate>("users/1", "ByHour", Some("HR"))
            .unwrap();
        assert_eq!(ts.name(), "HR@ByHour");
    }

    #[test]
    fn entity_handles_need_a_tracked_entity() {
        let store = store();
        let mut session = store.open_session().expect("session");
        let untracked = crate::Doc::new(User { id: None }, Some("users/9".to_owned()));
        let error = session
            .time_series_for_entity(&untracked, "HeartRate")
            .unwrap_err()
            .to_string();
        assert!(error.contains("not associated with the session"), "{error}");

        let doc = session
            .store_with_id(User { id: None }, "users/1")
            .expect("store");
        let ts = session.time_series_for_entity(&doc, "HeartRate").unwrap();
        assert_eq!(ts.document_id(), "users/1");
    }

    #[test]
    fn deleted_documents_reject_changes() {
        let store = store();
        let mut session = store.open_session().expect("session");
        let doc = session
            .store_with_id(User { id: None }, "users/1")
            .expect("store");
        session.delete(&doc).expect("delete");
        let at = Utc.with_ymd_and_hms(2024, 1, 1, 0, 0, 0).unwrap();
        let error = session
            .time_series_for("users/1", "HeartRate")
            .unwrap()
            .append(at, [1.0])
            .unwrap_err()
            .to_string();
        assert!(error.contains("already deleted in this session"), "{error}");
    }

    #[test]
    fn reads_are_send() {
        let store = store();
        let mut session = store.open_session().expect("session");
        let mut ts = session.time_series_for("users/1", "HeartRate").unwrap();
        assert_send(&std::future::IntoFuture::into_future(
            ts.get().include_document().include_tags(),
        ));
        let mut typed = session
            .typed_time_series_for::<HeartRate>("users/1", None)
            .unwrap();
        let entry = TypedTimeSeriesEntry::new(Utc::now(), HeartRate { bpm: 1.0 });
        typed.append_entry(&entry).unwrap();
        assert_send(&std::future::IntoFuture::into_future(typed.get()));
        assert_eq!(HeartRate::value_names(), ["Bpm"]);
    }
}
