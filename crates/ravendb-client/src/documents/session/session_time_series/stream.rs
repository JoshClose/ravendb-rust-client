//! Port of the streaming half of `AsyncSessionDocumentTimeSeries.cs` (`StreamAsync`,
//! `GetTimeSeriesStreamResult`, `IAsyncTimeSeriesStreamingBase<T>`) and its sync twin in
//! `SessionDocumentTimeSeries.cs` (`Stream`, `ITimeSeriesStreamingBase<T>`): streaming the
//! entries of one time series of one document, with `TimeSeriesStreamOperation`.

use super::document_time_series::TimeSeriesHandle;
use crate::documents::operations::time_series::TimeSeriesEntryType;
use crate::documents::session::TimeSeriesEntryStream;
use crate::documents::session::operations::stream_operation::{
    StreamOperation, TimeSeriesStreamOperation,
};
use crate::exceptions::{Error, Result};
use crate::http::RavenCommand;
use chrono::{DateTime, TimeDelta, Utc};
use futures_util::future::BoxFuture;
use std::fmt;
use std::future::IntoFuture;
use std::marker::PhantomData;
use std::sync::Arc;

/// A stream of the entries of a time series in a session: `stream()` on a time-series
/// handle. Await it for a [`TimeSeriesEntryStream`] of `E`:
/// [`TimeSeriesEntry`](crate::documents::operations::time_series::TimeSeriesEntry), or the
/// typed entries of the typed handles.
///
/// Port of `StreamAsync(from, to, offset)`. Unlike `get()`, the entries are read from the
/// response one by one while it arrives, so a series of any length can be read; the
/// session's cache is neither read nor filled, and the request doesn't count against the
/// session's request limit (as in C#).
///
/// ```no_run
/// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// use futures_util::TryStreamExt;
///
/// let mut session = store.open_session()?;
/// let mut entries = session
///     .time_series_for("users/1", "HeartRate")?
///     .stream()
///     .from("2024-01-01T00:00:00Z".parse().unwrap())
///     .await?;
/// while let Some(entry) = entries.try_next().await? {
///     println!("{}: {:?}", entry.timestamp, entry.values);
/// }
/// # Ok(())
/// # }
/// ```
///
/// A document or a time series that doesn't exist gives an empty stream.
#[must_use = "a stream does nothing until it is awaited"]
pub struct TimeSeriesStreamBuilder<'h, 's, E> {
    handle: &'h mut TimeSeriesHandle<'s>,
    from: Option<DateTime<Utc>>,
    to: Option<DateTime<Utc>>,
    offset: Option<TimeDelta>,
    _entry: PhantomData<fn() -> E>,
}

impl<'h, 's, E> TimeSeriesStreamBuilder<'h, 's, E> {
    pub(crate) fn new(handle: &'h mut TimeSeriesHandle<'s>) -> Self {
        Self {
            handle,
            from: None,
            to: None,
            offset: None,
            _entry: PhantomData,
        }
    }

    /// Port of `from`: the first timestamp to read (inclusive; the first entry by default).
    pub fn from(mut self, from: DateTime<Utc>) -> Self {
        self.from = Some(from);
        self
    }

    /// Port of `to`: the last timestamp to read (inclusive; the last entry by default).
    pub fn to(mut self, to: DateTime<Utc>) -> Self {
        self.to = Some(to);
        self
    }

    /// Port of `offset`: a time the server adds to the timestamp of every entry it returns,
    /// such as a time zone's offset from UTC (negative west of it). `from` and `to` still
    /// select by the stored timestamps.
    ///
    /// The entries then hold shifted, local times: their `timestamp` is that local time
    /// written as if it were UTC (C# gets a `DateTime` of kind `Unspecified`).
    pub fn offset(mut self, offset: TimeDelta) -> Self {
        self.offset = Some(offset);
        self
    }
}

impl<E> fmt::Debug for TimeSeriesStreamBuilder<'_, '_, E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TimeSeriesStreamBuilder")
            .field("time_series", &self.handle)
            .field("from", &self.from)
            .field("to", &self.to)
            .field("offset", &self.offset)
            .finish()
    }
}

impl<'h, 's, E: TimeSeriesEntryType + Send + 'static> IntoFuture
    for TimeSeriesStreamBuilder<'h, 's, E>
{
    type Output = Result<TimeSeriesEntryStream<E>>;
    type IntoFuture = BoxFuture<'h, Self::Output>;

    /// Port of `GetTimeSeriesStreamResult<TTValues>`.
    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let TimeSeriesStreamBuilder {
                handle,
                from,
                to,
                offset,
                ..
            } = self;
            let operation = TimeSeriesStreamOperation::new(
                handle.document_id.as_str(),
                handle.name.as_str(),
                from,
                to,
                offset,
            )?;
            let mut command = operation.create_request();
            let session = &*handle.session;
            let executor = Arc::clone(&session.request_executor);
            executor
                .execute(&mut command, Some(&session.session_info))
                .await?;
            // C# dereferences the missing result; a time-series stream never gets a 404 (a
            // missing document or time series is an empty stream).
            let response = command.into_result().ok_or_else(Error::invalid_response)?;
            let results = StreamOperation::new().set_result(response).await?;
            Ok(TimeSeriesEntryStream::of_document(results))
        })
    }
}

/// The `stream()` method every time-series handle has (C#'s
/// `IAsyncTimeSeriesStreamingBase<T>.StreamAsync`).
macro_rules! stream_method {
    ($entry:ty, $what:literal) => {
        /// Port of `StreamAsync(from, to, offset)`: streams the entries as
        #[doc = $what]
        /// read from the response one by one. Set the range and the offset on the builder,
        /// then await it for a
        /// [`TimeSeriesEntryStream`]($crate::documents::session::TimeSeriesEntryStream).
        ///
        /// Unlike `get()`, it reads a series of any length without holding it in memory,
        /// and it neither reads nor fills the session's cache.
        pub fn stream(
            &mut self,
        ) -> $crate::documents::session::TimeSeriesStreamBuilder<'_, 's, $entry> {
            $crate::documents::session::TimeSeriesStreamBuilder::new(&mut self.inner)
        }
    };
}
pub(crate) use stream_method;

#[cfg(test)]
mod tests {
    use crate::DocumentStore;
    use crate::documents::operations::time_series::{
        TimeSeriesEntry, TimeSeriesRollupEntry, TimeSeriesValues, TypedTimeSeriesEntry,
    };
    use crate::documents::session::TimeSeriesEntryStream;
    use chrono::TimeDelta;
    use std::future::IntoFuture;

    #[derive(Debug, Default, PartialEq)]
    struct HeartRate {
        bpm: f64,
    }

    impl TimeSeriesValues for HeartRate {
        fn value_names() -> &'static [&'static str] {
            &["Bpm"]
        }

        fn to_values(&self) -> Vec<f64> {
            vec![self.bpm]
        }

        fn from_values(values: &[f64]) -> Self {
            Self {
                bpm: values.first().copied().unwrap_or(f64::NAN),
            }
        }
    }

    fn store() -> DocumentStore {
        DocumentStore::builder()
            .urls(["http://127.0.0.1:1"])
            .database("db")
            .initialize()
            .unwrap()
    }

    #[test]
    fn every_handle_streams_its_entry_type() {
        fn assert_send<T: Send>(_: &T) {}
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<TimeSeriesEntryStream<TimeSeriesEntry>>();
        assert_send_sync::<TimeSeriesEntryStream<TypedTimeSeriesEntry<HeartRate>>>();
        assert_send_sync::<TimeSeriesEntryStream<TimeSeriesRollupEntry<HeartRate>>>();

        let at = "2024-01-01T00:00:00Z".parse().unwrap();
        let store = store();
        let mut session = store.open_session().unwrap();
        let mut series = session.time_series_for("users/1", "HeartRate").unwrap();
        let builder = series.stream().from(at).to(at).offset(TimeDelta::hours(-2));
        let debug = format!("{builder:?}");
        assert!(debug.contains("HeartRate"), "{debug}");
        assert!(debug.contains("offset"), "{debug}");
        assert_send(&builder.into_future());

        let mut series = session
            .incremental_time_series_for("users/1", "INC:Downloads")
            .unwrap();
        assert_send(&series.stream().into_future());
        let mut series = session
            .typed_time_series_for::<HeartRate>("users/1", Some("HeartRate"))
            .unwrap();
        assert_send(&series.stream().into_future());
        let mut series = session
            .time_series_rollup_for::<HeartRate>("users/1", "ByHour", Some("HeartRate"))
            .unwrap();
        assert_send(&series.stream().into_future());
        let mut series = session
            .typed_incremental_time_series_for::<HeartRate>("users/1", Some("INC:Downloads"))
            .unwrap();
        assert_send(&series.stream().into_future());
    }

    #[tokio::test]
    async fn a_stream_is_one_request_outside_the_session_budget() {
        let store = store();
        let mut session = store.open_session().unwrap();
        let mut series = session.time_series_for("users/1", "HeartRate").unwrap();
        // Nothing listens there: the request fails, without counting as a session request.
        assert!(series.stream().await.is_err());
        assert_eq!(session.advanced().number_of_requests(), 0);
    }
}
