//! Blocking bulk insert: [`BulkInsertOperation`] and its counter, time-series (plain and
//! typed) and attachment writers.
//!
//! The options are the async API's
//! ([`BulkInsertOptions`](crate::documents::bulk_insert::BulkInsertOptions)).

use crate::blocking::forward_builder;
use crate::blocking::runtime::{Runtime, inside_runtime};
use crate::documents::EventRegistration;
use crate::documents::bulk_insert::{
    AttachmentsBulkInsert as AsyncAttachmentsBulkInsert,
    BulkInsertOperation as AsyncBulkInsertOperation, CountersBulkInsert as AsyncCountersBulkInsert,
    StoreAttachment as AsyncStoreAttachment, TimeSeriesBulkInsert as AsyncTimeSeriesBulkInsert,
    TypedTimeSeriesBulkInsert as AsyncTypedTimeSeriesBulkInsert,
};
use crate::documents::operations::BulkInsertProgress;
use crate::documents::operations::attachments::RemoteAttachmentParameters;
use crate::documents::operations::time_series::{TimeSeriesValues, TypedTimeSeriesEntry};
use crate::documents::session::Document;
use crate::exceptions::Result;
use crate::http::StreamBody;
use bytes::Bytes;
use chrono::{DateTime, Utc};
use serde_json::{Map, Value};
use std::fmt;
use std::io::{self, Read};

/// The blocking form of [`crate::documents::bulk_insert::BulkInsertOperation`]: writes many
/// documents in one long request, from
/// [`DocumentStore::bulk_insert`](crate::blocking::DocumentStore::bulk_insert).
///
/// Call [`finish`](Self::finish) to send what's left and learn whether it worked. Dropping
/// the operation without finishing it finishes it anyway, blocking, and ignores the result
/// (like [`std::io::BufWriter`] flushing on drop).
///
/// ```no_run
/// # use ravendb_client::Document;
/// # use serde::{Deserialize, Serialize};
/// # #[derive(Serialize, Deserialize, Document)]
/// # struct User { #[serde(default)] id: Option<String>, name: String }
/// # fn demo(store: ravendb_client::blocking::DocumentStore) -> ravendb_client::Result<()> {
/// let mut bulk_insert = store.bulk_insert()?;
/// for i in 0..1000 {
///     bulk_insert.store(&User { id: None, name: format!("User {i}") })?;
/// }
/// bulk_insert.finish()?;
/// # Ok(()) }
/// ```
pub struct BulkInsertOperation {
    /// `None` once finished.
    inner: Option<AsyncBulkInsertOperation>,
    runtime: Runtime,
}

impl fmt::Debug for BulkInsertOperation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.inner {
            Some(inner) => fmt::Debug::fmt(inner, f),
            None => f.write_str("BulkInsertOperation { finished }"),
        }
    }
}

impl BulkInsertOperation {
    pub(crate) fn new(inner: AsyncBulkInsertOperation, runtime: Runtime) -> Self {
        Self {
            inner: Some(inner),
            runtime,
        }
    }

    fn inner(&self) -> &AsyncBulkInsertOperation {
        self.inner
            .as_ref()
            .expect("the operation is only taken by finish, which consumes it")
    }

    /// The async operation and the runtime, borrowed apart so a writer can hold both.
    fn parts(&mut self) -> (&mut AsyncBulkInsertOperation, &Runtime) {
        let inner = self
            .inner
            .as_mut()
            .expect("the operation is only taken by finish, which consumes it");
        (inner, &self.runtime)
    }

    /// Same as [`operation_id`](AsyncBulkInsertOperation::operation_id) in the async API.
    pub fn operation_id(&self) -> Option<i64> {
        self.inner().operation_id()
    }

    /// Same as [`on_progress`](AsyncBulkInsertOperation::on_progress) in the async API. The
    /// handler runs inside the store's runtime: it must not call the blocking API.
    pub fn on_progress(
        &self,
        handler: impl Fn(&BulkInsertProgress) + Send + Sync + 'static,
    ) -> EventRegistration {
        self.inner().on_progress(handler)
    }

    /// Same as [`store`](AsyncBulkInsertOperation::store) in the async API: writes an entity,
    /// generating its id, and returns the id.
    pub fn store<T: Document>(&mut self, entity: &T) -> Result<String> {
        let (inner, runtime) = self.parts();
        runtime.block_on(inner.store(entity))
    }

    /// Same as [`store_with_id`](AsyncBulkInsertOperation::store_with_id) in the async API.
    pub fn store_with_id<T: Document>(&mut self, entity: &T, id: &str) -> Result<()> {
        let (inner, runtime) = self.parts();
        runtime.block_on(inner.store_with_id(entity, id))
    }

    /// Same as [`store_with_metadata`](AsyncBulkInsertOperation::store_with_metadata) in the
    /// async API.
    pub fn store_with_metadata<T: Document>(
        &mut self,
        entity: &T,
        metadata: Map<String, Value>,
    ) -> Result<String> {
        let (inner, runtime) = self.parts();
        runtime.block_on(inner.store_with_metadata(entity, metadata))
    }

    /// Same as
    /// [`store_with_id_and_metadata`](AsyncBulkInsertOperation::store_with_id_and_metadata) in
    /// the async API.
    pub fn store_with_id_and_metadata<T: Document>(
        &mut self,
        entity: &T,
        id: &str,
        metadata: Map<String, Value>,
    ) -> Result<()> {
        let (inner, runtime) = self.parts();
        runtime.block_on(inner.store_with_id_and_metadata(entity, id, metadata))
    }

    /// Same as [`counters_for`](AsyncBulkInsertOperation::counters_for) in the async API.
    pub fn counters_for(&mut self, id: &str) -> Result<CountersBulkInsert<'_>> {
        let (inner, runtime) = self.parts();
        Ok(CountersBulkInsert {
            inner: inner.counters_for(id)?,
            runtime,
        })
    }

    /// Same as [`time_series_for`](AsyncBulkInsertOperation::time_series_for) in the async API.
    pub fn time_series_for(&mut self, id: &str, name: &str) -> Result<TimeSeriesBulkInsert<'_>> {
        let (inner, runtime) = self.parts();
        Ok(TimeSeriesBulkInsert {
            inner: inner.time_series_for(id, name)?,
            runtime,
        })
    }

    /// Same as
    /// [`typed_time_series_for`](AsyncBulkInsertOperation::typed_time_series_for) in the async
    /// API: a writer of entries whose values are a `V`; `name` defaults to the collection name
    /// the conventions give `V`.
    pub fn typed_time_series_for<V: TimeSeriesValues + 'static>(
        &mut self,
        id: &str,
        name: Option<&str>,
    ) -> Result<TypedTimeSeriesBulkInsert<'_, V>> {
        let (inner, runtime) = self.parts();
        Ok(TypedTimeSeriesBulkInsert {
            inner: inner.typed_time_series_for(id, name)?,
            runtime,
        })
    }

    /// Same as [`attachments_for`](AsyncBulkInsertOperation::attachments_for) in the async API.
    pub fn attachments_for(&mut self, id: &str) -> Result<AttachmentsBulkInsert<'_>> {
        let (inner, runtime) = self.parts();
        Ok(AttachmentsBulkInsert {
            inner: inner.attachments_for(id)?,
            runtime,
        })
    }

    /// Same as [`abort`](AsyncBulkInsertOperation::abort) in the async API: stops the
    /// operation on the server.
    pub fn abort(&mut self) -> Result<()> {
        let (inner, runtime) = self.parts();
        runtime.block_on(inner.abort())
    }

    /// Same as [`finish`](AsyncBulkInsertOperation::finish) in the async API: sends what's
    /// left, ends the request and waits for the server to confirm.
    pub fn finish(mut self) -> Result<()> {
        let inner = self
            .inner
            .take()
            .expect("the operation is only taken by finish, which consumes it");
        self.runtime.block_on(inner.finish())
    }
}

impl Drop for BulkInsertOperation {
    fn drop(&mut self) {
        let Some(inner) = self.inner.take() else {
            return;
        };
        if inside_runtime() {
            // Can't block here: the async operation's own drop finishes it in the background
            // on the store's runtime.
            let _guard = self.runtime.enter();
            drop(inner);
        } else {
            let _ = self.runtime.block_on(inner.finish());
        }
    }
}

/// The blocking form of [`crate::documents::bulk_insert::CountersBulkInsert`]: increments
/// counters of one document, from [`BulkInsertOperation::counters_for`].
pub struct CountersBulkInsert<'a> {
    inner: AsyncCountersBulkInsert<'a>,
    runtime: &'a Runtime,
}

impl fmt::Debug for CountersBulkInsert<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.inner, f)
    }
}

impl CountersBulkInsert<'_> {
    /// Same as [`increment`](AsyncCountersBulkInsert::increment) in the async API.
    pub fn increment(&mut self, name: &str, delta: i64) -> Result<()> {
        self.runtime.block_on(self.inner.increment(name, delta))
    }
}

/// The blocking form of [`crate::documents::bulk_insert::TimeSeriesBulkInsert`]: appends
/// entries to one time series, from [`BulkInsertOperation::time_series_for`].
pub struct TimeSeriesBulkInsert<'a> {
    inner: AsyncTimeSeriesBulkInsert<'a>,
    runtime: &'a Runtime,
}

impl fmt::Debug for TimeSeriesBulkInsert<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.inner, f)
    }
}

impl TimeSeriesBulkInsert<'_> {
    /// Same as [`append`](AsyncTimeSeriesBulkInsert::append) in the async API.
    pub fn append(&mut self, timestamp: DateTime<Utc>, value: f64) -> Result<()> {
        self.runtime.block_on(self.inner.append(timestamp, value))
    }

    /// Same as [`append_with_tag`](AsyncTimeSeriesBulkInsert::append_with_tag) in the async
    /// API.
    pub fn append_with_tag(
        &mut self,
        timestamp: DateTime<Utc>,
        value: f64,
        tag: &str,
    ) -> Result<()> {
        self.runtime
            .block_on(self.inner.append_with_tag(timestamp, value, tag))
    }

    /// Same as [`append_values`](AsyncTimeSeriesBulkInsert::append_values) in the async API.
    pub fn append_values(&mut self, timestamp: DateTime<Utc>, values: &[f64]) -> Result<()> {
        self.runtime
            .block_on(self.inner.append_values(timestamp, values))
    }

    /// Same as [`append_values_with_tag`](AsyncTimeSeriesBulkInsert::append_values_with_tag) in
    /// the async API.
    pub fn append_values_with_tag(
        &mut self,
        timestamp: DateTime<Utc>,
        values: &[f64],
        tag: &str,
    ) -> Result<()> {
        self.runtime
            .block_on(self.inner.append_values_with_tag(timestamp, values, tag))
    }
}

/// The blocking form of [`crate::documents::bulk_insert::TypedTimeSeriesBulkInsert`]: appends
/// entries whose values are a `V` to one time series, from
/// [`BulkInsertOperation::typed_time_series_for`].
pub struct TypedTimeSeriesBulkInsert<'a, V> {
    inner: AsyncTypedTimeSeriesBulkInsert<'a, V>,
    runtime: &'a Runtime,
}

impl<V> fmt::Debug for TypedTimeSeriesBulkInsert<'_, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.inner, f)
    }
}

impl<V: TimeSeriesValues> TypedTimeSeriesBulkInsert<'_, V> {
    /// Same as [`append`](AsyncTypedTimeSeriesBulkInsert::append) in the async API.
    pub fn append(&mut self, timestamp: DateTime<Utc>, value: &V) -> Result<()> {
        self.runtime.block_on(self.inner.append(timestamp, value))
    }

    /// Same as [`append_with_tag`](AsyncTypedTimeSeriesBulkInsert::append_with_tag) in the
    /// async API.
    pub fn append_with_tag(
        &mut self,
        timestamp: DateTime<Utc>,
        value: &V,
        tag: &str,
    ) -> Result<()> {
        self.runtime
            .block_on(self.inner.append_with_tag(timestamp, value, tag))
    }

    /// Same as [`append_entry`](AsyncTypedTimeSeriesBulkInsert::append_entry) in the async
    /// API.
    pub fn append_entry(&mut self, entry: &TypedTimeSeriesEntry<V>) -> Result<()> {
        self.runtime.block_on(self.inner.append_entry(entry))
    }
}

/// The blocking form of [`crate::documents::bulk_insert::AttachmentsBulkInsert`]: stores
/// attachments of one document, from [`BulkInsertOperation::attachments_for`].
pub struct AttachmentsBulkInsert<'a> {
    inner: AsyncAttachmentsBulkInsert<'a>,
    runtime: &'a Runtime,
}

impl fmt::Debug for AttachmentsBulkInsert<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.inner, f)
    }
}

impl AttachmentsBulkInsert<'_> {
    /// Same as [`store`](AsyncAttachmentsBulkInsert::store) in the async API; finish with
    /// `wait()`.
    pub fn store(
        &mut self,
        name: impl Into<String>,
        content: impl Into<Bytes>,
    ) -> StoreAttachment<'_> {
        StoreAttachment {
            inner: self.inner.store(name, content),
            runtime: self.runtime,
        }
    }

    /// The blocking form of [`store_stream`](AsyncAttachmentsBulkInsert::store_stream): an
    /// attachment of `length` bytes read from `reader` while it is sent (on the runtime's
    /// blocking threads); finish with `wait()`.
    pub fn store_stream<R>(
        &mut self,
        name: impl Into<String>,
        reader: R,
        length: u64,
    ) -> StoreAttachment<'_>
    where
        R: Read + Send + 'static,
    {
        StoreAttachment {
            inner: self.inner.store_stream(name, reader_body(reader), length),
            runtime: self.runtime,
        }
    }
}

/// The blocking form of [`crate::documents::bulk_insert::StoreAttachment`]; finish it with
/// [`wait`](Self::wait).
#[must_use = "an attachment is not stored until it is waited for"]
pub struct StoreAttachment<'a> {
    inner: AsyncStoreAttachment<'a>,
    runtime: &'a Runtime,
}

impl fmt::Debug for StoreAttachment<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.inner, f)
    }
}

impl StoreAttachment<'_> {
    forward_builder!(AsyncStoreAttachment {
        fn content_type(content_type: impl Into<String>);
        fn remote_parameters(parameters: RemoteAttachmentParameters);
    });

    /// Writes the attachment (awaiting the async builder).
    pub fn wait(self) -> Result<()> {
        self.runtime.block_on(self.inner)
    }
}

/// How much of a [`Read`] each blocking read takes.
const CHUNK_SIZE: usize = 64 * 1024;

/// A request body read from a [`Read`] on the runtime's blocking threads.
pub(crate) fn reader_body<R: Read + Send + 'static>(reader: R) -> StreamBody {
    let stream = futures_util::stream::unfold(Some(reader), |reader| async move {
        let mut reader = reader?;
        let read = tokio::task::spawn_blocking(move || {
            let mut chunk = vec![0; CHUNK_SIZE];
            let result = loop {
                match reader.read(&mut chunk) {
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                    result => break result,
                }
            };
            (reader, chunk, result)
        })
        .await;
        match read {
            Ok((_, _, Ok(0))) => None,
            Ok((reader, mut chunk, Ok(read))) => {
                chunk.truncate(read);
                Some((Ok(Bytes::from(chunk)), Some(reader)))
            }
            Ok((_, _, Err(e))) => Some((Err(e), None)),
            Err(e) => Some((Err(io::Error::other(e)), None)),
        }
    });
    StreamBody::new(stream)
}
