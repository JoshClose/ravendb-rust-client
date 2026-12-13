//! Time series in the blocking session: the handles from
//! [`DocumentSession::time_series_for`] and its typed and incremental variants,
//! [`TimeSeriesGetBuilder`] and [`TimeSeriesStreamBuilder`].

use super::DocumentSession;
use super::stream::TimeSeriesEntryStream;
use crate::TimeSeriesValues;
use crate::blocking::forward_builder;
use crate::blocking::runtime::Runtime;
use crate::documents::operations::time_series::{
    TimeSeriesEntry, TimeSeriesEntryType, TimeSeriesRollupEntry, TypedTimeSeriesEntry,
};
use crate::documents::session::{
    Doc, SessionDocumentIncrementalTimeSeries as AsyncSessionDocumentIncrementalTimeSeries,
    SessionDocumentRollupTypedTimeSeries as AsyncSessionDocumentRollupTypedTimeSeries,
    SessionDocumentTimeSeries as AsyncSessionDocumentTimeSeries,
    SessionDocumentTypedIncrementalTimeSeries as AsyncSessionDocumentTypedIncrementalTimeSeries,
    SessionDocumentTypedTimeSeries as AsyncSessionDocumentTypedTimeSeries,
    TimeSeriesGetBuilder as AsyncTimeSeriesGetBuilder,
    TimeSeriesStreamBuilder as AsyncTimeSeriesStreamBuilder,
};
use crate::exceptions::Result;
use chrono::{DateTime, TimeDelta, Utc};
use std::fmt;

/// The blocking form of [`crate::documents::session::TimeSeriesGetBuilder`]: a read of a
/// time series' entries, from a handle's `get()`; [`wait`](Self::wait) runs it.
#[must_use = "a read does nothing until it is waited for"]
pub struct TimeSeriesGetBuilder<'h, 's, E> {
    inner: AsyncTimeSeriesGetBuilder<'h, 's, E>,
    runtime: &'h Runtime,
}

impl<E> fmt::Debug for TimeSeriesGetBuilder<'_, '_, E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.inner, f)
    }
}

impl<E> TimeSeriesGetBuilder<'_, '_, E> {
    forward_builder!(AsyncTimeSeriesGetBuilder {
        fn from(from: DateTime<Utc>);
        fn to(to: DateTime<Utc>);
        fn start(start: i32);
        fn page_size(page_size: i32);
    });
}

impl TimeSeriesGetBuilder<'_, '_, TimeSeriesEntry> {
    forward_builder!(AsyncTimeSeriesGetBuilder {
        fn include_document();
        fn include_tags();
    });
}

impl<E: TimeSeriesEntryType + Send> TimeSeriesGetBuilder<'_, '_, E> {
    /// Reads the entries (awaiting the async builder): `None` if the time series doesn't
    /// exist.
    pub fn wait(self) -> Result<Option<Vec<E>>> {
        self.runtime.block_on(self.inner)
    }
}

/// The blocking form of [`crate::documents::session::TimeSeriesStreamBuilder`]: a stream of a
/// time series' entries, from a handle's `stream()`; [`wait`](Self::wait) starts it.
///
/// ```no_run
/// # fn demo(store: ravendb_client::blocking::DocumentStore) -> ravendb_client::Result<()> {
/// let mut session = store.open_session()?;
/// let entries = session.time_series_for("users/1", "HeartRate")?.stream().wait()?;
/// for entry in entries {
///     let entry = entry?;
///     println!("{}: {:?}", entry.timestamp, entry.values);
/// }
/// # Ok(()) }
/// ```
#[must_use = "a stream does nothing until it is waited for"]
pub struct TimeSeriesStreamBuilder<'h, 's, E> {
    inner: AsyncTimeSeriesStreamBuilder<'h, 's, E>,
    runtime: &'h Runtime,
}

impl<E> fmt::Debug for TimeSeriesStreamBuilder<'_, '_, E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.inner, f)
    }
}

impl<E> TimeSeriesStreamBuilder<'_, '_, E> {
    forward_builder!(AsyncTimeSeriesStreamBuilder {
        fn from(from: DateTime<Utc>);
        fn to(to: DateTime<Utc>);
        fn offset(offset: TimeDelta);
    });
}

impl<E: TimeSeriesEntryType + Send + 'static> TimeSeriesStreamBuilder<'_, '_, E> {
    /// Starts the stream (awaiting the async builder) and returns the entries as an
    /// [`Iterator`], read from the response one by one.
    pub fn wait(self) -> Result<TimeSeriesEntryStream<E>> {
        let entries = self.runtime.block_on(self.inner)?;
        Ok(TimeSeriesEntryStream::new(entries, self.runtime.clone()))
    }
}

/// The delete methods and getters every handle has.
macro_rules! handle_methods {
    () => {
        /// Same as `delete_at` in the async API: deletes the entry at `at` on the next
        /// `save_changes`.
        pub fn delete_at(&mut self, at: DateTime<Utc>) -> Result<()> {
            self.inner.delete_at(at)
        }

        /// Same as `delete_range` in the async API: deletes the entries between `from` and
        /// `to` (inclusive; `None` is open-ended) on the next `save_changes`.
        pub fn delete_range(
            &mut self,
            from: Option<DateTime<Utc>>,
            to: Option<DateTime<Utc>>,
        ) -> Result<()> {
            self.inner.delete_range(from, to)
        }

        /// Same as `delete_all` in the async API: deletes every entry on the next
        /// `save_changes`.
        pub fn delete_all(&mut self) -> Result<()> {
            self.inner.delete_all()
        }

        /// The document the time series belongs to.
        pub fn document_id(&self) -> &str {
            self.inner.document_id()
        }

        /// The name of the time series.
        pub fn name(&self) -> &str {
            self.inner.name()
        }
    };
}

/// Declares a handle wrapper.
macro_rules! handle {
    ($(#[$attr:meta])* $name:ident, $async:ident) => {
        $(#[$attr])*
        pub struct $name<'s> {
            inner: $async<'s>,
            runtime: &'s Runtime,
        }

        impl fmt::Debug for $name<'_> {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                fmt::Debug::fmt(&self.inner, f)
            }
        }
    };
    ($(#[$attr:meta])* $name:ident<V>, $async:ident) => {
        $(#[$attr])*
        pub struct $name<'s, V> {
            inner: $async<'s, V>,
            runtime: &'s Runtime,
        }

        impl<V> fmt::Debug for $name<'_, V> {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                fmt::Debug::fmt(&self.inner, f)
            }
        }
    };
}

handle!(
    /// The blocking form of [`crate::documents::session::SessionDocumentTimeSeries`]: a time
    /// series of one document, from [`DocumentSession::time_series_for`].
    ///
    /// ```no_run
    /// # fn demo(store: ravendb_client::blocking::DocumentStore) -> ravendb_client::Result<()> {
    /// let mut session = store.open_session()?;
    /// let now = chrono::Utc::now();
    /// session.time_series_for("users/1", "HeartRate")?.append(now, [72.0])?;
    /// session.save_changes()?;
    ///
    /// let entries = session.time_series_for("users/1", "HeartRate")?.get().wait()?;
    /// # Ok(()) }
    /// ```
    SessionDocumentTimeSeries,
    AsyncSessionDocumentTimeSeries
);

impl<'s> SessionDocumentTimeSeries<'s> {
    handle_methods!();

    /// Same as [`append`](AsyncSessionDocumentTimeSeries::append) in the async API.
    pub fn append(&mut self, timestamp: DateTime<Utc>, values: impl Into<Vec<f64>>) -> Result<()> {
        self.inner.append(timestamp, values)
    }

    /// Same as [`append_with_tag`](AsyncSessionDocumentTimeSeries::append_with_tag) in the
    /// async API.
    pub fn append_with_tag(
        &mut self,
        timestamp: DateTime<Utc>,
        values: impl Into<Vec<f64>>,
        tag: impl Into<String>,
    ) -> Result<()> {
        self.inner.append_with_tag(timestamp, values, tag)
    }

    /// Same as [`get`](AsyncSessionDocumentTimeSeries::get) in the async API; finish with
    /// `wait()`.
    pub fn get(&mut self) -> TimeSeriesGetBuilder<'_, 's, TimeSeriesEntry> {
        TimeSeriesGetBuilder {
            inner: self.inner.get(),
            runtime: self.runtime,
        }
    }

    /// Same as [`stream`](AsyncSessionDocumentTimeSeries::stream) in the async API; finish with `wait()`.
    pub fn stream(&mut self) -> TimeSeriesStreamBuilder<'_, 's, TimeSeriesEntry> {
        TimeSeriesStreamBuilder {
            inner: self.inner.stream(),
            runtime: self.runtime,
        }
    }
}

handle!(
    /// The blocking form of
    /// [`crate::documents::session::SessionDocumentIncrementalTimeSeries`], from
    /// [`DocumentSession::incremental_time_series_for`].
    SessionDocumentIncrementalTimeSeries,
    AsyncSessionDocumentIncrementalTimeSeries
);

impl<'s> SessionDocumentIncrementalTimeSeries<'s> {
    handle_methods!();

    /// Same as [`increment`](AsyncSessionDocumentIncrementalTimeSeries::increment) in the
    /// async API.
    pub fn increment(
        &mut self,
        timestamp: DateTime<Utc>,
        values: impl Into<Vec<f64>>,
    ) -> Result<()> {
        self.inner.increment(timestamp, values)
    }

    /// Same as [`increment_now`](AsyncSessionDocumentIncrementalTimeSeries::increment_now) in
    /// the async API.
    pub fn increment_now(&mut self, values: impl Into<Vec<f64>>) -> Result<()> {
        self.inner.increment_now(values)
    }

    /// Same as [`get`](AsyncSessionDocumentIncrementalTimeSeries::get) in the async API.
    pub fn get(&mut self) -> TimeSeriesGetBuilder<'_, 's, TimeSeriesEntry> {
        TimeSeriesGetBuilder {
            inner: self.inner.get(),
            runtime: self.runtime,
        }
    }

    /// Same as [`stream`](AsyncSessionDocumentIncrementalTimeSeries::stream) in the async API; finish with `wait()`.
    pub fn stream(&mut self) -> TimeSeriesStreamBuilder<'_, 's, TimeSeriesEntry> {
        TimeSeriesStreamBuilder {
            inner: self.inner.stream(),
            runtime: self.runtime,
        }
    }
}

handle!(
    /// The blocking form of [`crate::documents::session::SessionDocumentTypedTimeSeries`],
    /// from [`DocumentSession::typed_time_series_for`].
    SessionDocumentTypedTimeSeries<V>,
    AsyncSessionDocumentTypedTimeSeries
);

impl<'s, V: TimeSeriesValues + Send + 'static> SessionDocumentTypedTimeSeries<'s, V> {
    handle_methods!();

    /// Same as [`append`](AsyncSessionDocumentTypedTimeSeries::append) in the async API.
    pub fn append(&mut self, timestamp: DateTime<Utc>, value: &V) -> Result<()> {
        self.inner.append(timestamp, value)
    }

    /// Same as [`append_with_tag`](AsyncSessionDocumentTypedTimeSeries::append_with_tag) in the
    /// async API.
    pub fn append_with_tag(
        &mut self,
        timestamp: DateTime<Utc>,
        value: &V,
        tag: impl Into<String>,
    ) -> Result<()> {
        self.inner.append_with_tag(timestamp, value, tag)
    }

    /// Same as [`append_entry`](AsyncSessionDocumentTypedTimeSeries::append_entry) in the
    /// async API.
    pub fn append_entry(&mut self, entry: &TypedTimeSeriesEntry<V>) -> Result<()> {
        self.inner.append_entry(entry)
    }

    /// Same as [`get`](AsyncSessionDocumentTypedTimeSeries::get) in the async API.
    pub fn get(&mut self) -> TimeSeriesGetBuilder<'_, 's, TypedTimeSeriesEntry<V>> {
        TimeSeriesGetBuilder {
            inner: self.inner.get(),
            runtime: self.runtime,
        }
    }

    /// Same as [`stream`](AsyncSessionDocumentTypedTimeSeries::stream) in the async API; finish with `wait()`.
    pub fn stream(&mut self) -> TimeSeriesStreamBuilder<'_, 's, TypedTimeSeriesEntry<V>> {
        TimeSeriesStreamBuilder {
            inner: self.inner.stream(),
            runtime: self.runtime,
        }
    }
}

handle!(
    /// The blocking form of
    /// [`crate::documents::session::SessionDocumentRollupTypedTimeSeries`], from
    /// [`DocumentSession::time_series_rollup_for`].
    SessionDocumentRollupTypedTimeSeries<V>,
    AsyncSessionDocumentRollupTypedTimeSeries
);

impl<'s, V: TimeSeriesValues + Send + 'static> SessionDocumentRollupTypedTimeSeries<'s, V> {
    handle_methods!();

    /// Same as [`append_rollup`](AsyncSessionDocumentRollupTypedTimeSeries::append_rollup) in
    /// the async API.
    pub fn append_rollup(&mut self, entry: &TimeSeriesRollupEntry<V>) -> Result<()> {
        self.inner.append_rollup(entry)
    }

    /// Same as [`append`](AsyncSessionDocumentRollupTypedTimeSeries::append) in the async API.
    pub fn append(&mut self, timestamp: DateTime<Utc>, value: &V) -> Result<()> {
        self.inner.append(timestamp, value)
    }

    /// Same as [`append_entry`](AsyncSessionDocumentRollupTypedTimeSeries::append_entry) in
    /// the async API.
    pub fn append_entry(&mut self, entry: &TypedTimeSeriesEntry<V>) -> Result<()> {
        self.inner.append_entry(entry)
    }

    /// Same as [`get`](AsyncSessionDocumentRollupTypedTimeSeries::get) in the async API.
    pub fn get(&mut self) -> TimeSeriesGetBuilder<'_, 's, TimeSeriesRollupEntry<V>> {
        TimeSeriesGetBuilder {
            inner: self.inner.get(),
            runtime: self.runtime,
        }
    }

    /// Same as [`stream`](AsyncSessionDocumentRollupTypedTimeSeries::stream) in the async API; finish with `wait()`.
    pub fn stream(&mut self) -> TimeSeriesStreamBuilder<'_, 's, TimeSeriesRollupEntry<V>> {
        TimeSeriesStreamBuilder {
            inner: self.inner.stream(),
            runtime: self.runtime,
        }
    }
}

handle!(
    /// The blocking form of
    /// [`crate::documents::session::SessionDocumentTypedIncrementalTimeSeries`], from
    /// [`DocumentSession::typed_incremental_time_series_for`].
    SessionDocumentTypedIncrementalTimeSeries<V>,
    AsyncSessionDocumentTypedIncrementalTimeSeries
);

impl<'s, V: TimeSeriesValues + Send + 'static> SessionDocumentTypedIncrementalTimeSeries<'s, V> {
    handle_methods!();

    /// Same as [`increment`](AsyncSessionDocumentTypedIncrementalTimeSeries::increment) in the
    /// async API.
    pub fn increment(&mut self, timestamp: DateTime<Utc>, value: &V) -> Result<()> {
        self.inner.increment(timestamp, value)
    }

    /// Same as
    /// [`increment_now`](AsyncSessionDocumentTypedIncrementalTimeSeries::increment_now) in the
    /// async API.
    pub fn increment_now(&mut self, value: &V) -> Result<()> {
        self.inner.increment_now(value)
    }

    /// Same as [`get`](AsyncSessionDocumentTypedIncrementalTimeSeries::get) in the async API.
    pub fn get(&mut self) -> TimeSeriesGetBuilder<'_, 's, TypedTimeSeriesEntry<V>> {
        TimeSeriesGetBuilder {
            inner: self.inner.get(),
            runtime: self.runtime,
        }
    }

    /// Same as [`stream`](AsyncSessionDocumentTypedIncrementalTimeSeries::stream) in the async API; finish with `wait()`.
    pub fn stream(&mut self) -> TimeSeriesStreamBuilder<'_, 's, TypedTimeSeriesEntry<V>> {
        TimeSeriesStreamBuilder {
            inner: self.inner.stream(),
            runtime: self.runtime,
        }
    }
}

/// Time series.
impl DocumentSession {
    /// Same as [`time_series_for`](crate::DocumentSession::time_series_for) in the async API.
    pub fn time_series_for(
        &mut self,
        document_id: impl Into<String>,
        name: impl Into<String>,
    ) -> Result<SessionDocumentTimeSeries<'_>> {
        let (inner, runtime) = self.advanced.parts();
        Ok(SessionDocumentTimeSeries {
            inner: inner.time_series_for(document_id, name)?,
            runtime,
        })
    }

    /// Same as [`time_series_for_entity`](crate::DocumentSession::time_series_for_entity) in
    /// the async API.
    pub fn time_series_for_entity<T>(
        &mut self,
        doc: &Doc<T>,
        name: impl Into<String>,
    ) -> Result<SessionDocumentTimeSeries<'_>> {
        let (inner, runtime) = self.advanced.parts();
        Ok(SessionDocumentTimeSeries {
            inner: inner.time_series_for_entity(doc, name)?,
            runtime,
        })
    }

    /// Same as
    /// [`incremental_time_series_for`](crate::DocumentSession::incremental_time_series_for) in
    /// the async API.
    pub fn incremental_time_series_for(
        &mut self,
        document_id: impl Into<String>,
        name: impl Into<String>,
    ) -> Result<SessionDocumentIncrementalTimeSeries<'_>> {
        let (inner, runtime) = self.advanced.parts();
        Ok(SessionDocumentIncrementalTimeSeries {
            inner: inner.incremental_time_series_for(document_id, name)?,
            runtime,
        })
    }

    /// Same as
    /// [`incremental_time_series_for_entity`](crate::DocumentSession::incremental_time_series_for_entity)
    /// in the async API.
    pub fn incremental_time_series_for_entity<T>(
        &mut self,
        doc: &Doc<T>,
        name: impl Into<String>,
    ) -> Result<SessionDocumentIncrementalTimeSeries<'_>> {
        let (inner, runtime) = self.advanced.parts();
        Ok(SessionDocumentIncrementalTimeSeries {
            inner: inner.incremental_time_series_for_entity(doc, name)?,
            runtime,
        })
    }

    /// Same as [`typed_time_series_for`](crate::DocumentSession::typed_time_series_for) in the
    /// async API.
    pub fn typed_time_series_for<V: TimeSeriesValues + Send + 'static>(
        &mut self,
        document_id: impl Into<String>,
        name: Option<&str>,
    ) -> Result<SessionDocumentTypedTimeSeries<'_, V>> {
        let (inner, runtime) = self.advanced.parts();
        Ok(SessionDocumentTypedTimeSeries {
            inner: inner.typed_time_series_for(document_id, name)?,
            runtime,
        })
    }

    /// Same as
    /// [`typed_time_series_for_entity`](crate::DocumentSession::typed_time_series_for_entity)
    /// in the async API.
    pub fn typed_time_series_for_entity<V: TimeSeriesValues + Send + 'static>(
        &mut self,
        doc: &Doc<impl Sized>,
        name: Option<&str>,
    ) -> Result<SessionDocumentTypedTimeSeries<'_, V>> {
        let (inner, runtime) = self.advanced.parts();
        Ok(SessionDocumentTypedTimeSeries {
            inner: inner.typed_time_series_for_entity(doc, name)?,
            runtime,
        })
    }

    /// Same as [`time_series_rollup_for`](crate::DocumentSession::time_series_rollup_for) in
    /// the async API.
    pub fn time_series_rollup_for<V: TimeSeriesValues + Send + 'static>(
        &mut self,
        document_id: impl Into<String>,
        policy: &str,
        raw: Option<&str>,
    ) -> Result<SessionDocumentRollupTypedTimeSeries<'_, V>> {
        let (inner, runtime) = self.advanced.parts();
        Ok(SessionDocumentRollupTypedTimeSeries {
            inner: inner.time_series_rollup_for(document_id, policy, raw)?,
            runtime,
        })
    }

    /// Same as
    /// [`time_series_rollup_for_entity`](crate::DocumentSession::time_series_rollup_for_entity)
    /// in the async API.
    pub fn time_series_rollup_for_entity<V: TimeSeriesValues + Send + 'static>(
        &mut self,
        doc: &Doc<impl Sized>,
        policy: &str,
        raw: Option<&str>,
    ) -> Result<SessionDocumentRollupTypedTimeSeries<'_, V>> {
        let (inner, runtime) = self.advanced.parts();
        Ok(SessionDocumentRollupTypedTimeSeries {
            inner: inner.time_series_rollup_for_entity(doc, policy, raw)?,
            runtime,
        })
    }

    /// Same as
    /// [`typed_incremental_time_series_for`](crate::DocumentSession::typed_incremental_time_series_for)
    /// in the async API.
    pub fn typed_incremental_time_series_for<V: TimeSeriesValues + Send + 'static>(
        &mut self,
        document_id: impl Into<String>,
        name: Option<&str>,
    ) -> Result<SessionDocumentTypedIncrementalTimeSeries<'_, V>> {
        let (inner, runtime) = self.advanced.parts();
        Ok(SessionDocumentTypedIncrementalTimeSeries {
            inner: inner.typed_incremental_time_series_for(document_id, name)?,
            runtime,
        })
    }

    /// Same as
    /// [`typed_incremental_time_series_for_entity`](crate::DocumentSession::typed_incremental_time_series_for_entity)
    /// in the async API.
    pub fn typed_incremental_time_series_for_entity<V: TimeSeriesValues + Send + 'static>(
        &mut self,
        doc: &Doc<impl Sized>,
        name: Option<&str>,
    ) -> Result<SessionDocumentTypedIncrementalTimeSeries<'_, V>> {
        let (inner, runtime) = self.advanced.parts();
        Ok(SessionDocumentTypedIncrementalTimeSeries {
            inner: inner.typed_incremental_time_series_for_entity(doc, name)?,
            runtime,
        })
    }
}
