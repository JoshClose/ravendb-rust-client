//! Port of the typed `AsyncSessionDocumentTimeSeries<TValues>`
//! (`IAsyncSessionDocumentTypedTimeSeries`, `IAsyncSessionDocumentRollupTypedTimeSeries`,
//! `IAsyncSessionDocumentTypedIncrementalTimeSeries`) and the typed `TimeSeriesFor`,
//! `TimeSeriesRollupFor` and `IncrementalTimeSeriesFor` of the session.
//!
//! The session caches entries untyped and converts them when read, as C# does since
//! RavenDB-16060 (`GetTypedFromCache`).

use super::document_time_series::{TimeSeriesGetBuilder, TimeSeriesHandle, delete_methods};
use super::stream::stream_method;
use super::{validate_incremental_time_series_name, validate_time_series_name};
use crate::documents::conventions::EntityType;
use crate::documents::operations::time_series::{
    TimeSeriesRollupEntry, TimeSeriesValues, TypedTimeSeriesEntry,
};
use crate::documents::session::{AdvancedSessionOperations, Doc, DocumentSession};
use crate::exceptions::{Error, Result};
use chrono::{DateTime, Utc};
use std::fmt;
use std::marker::PhantomData;

/// Port of `TimeSeriesOperations.GetTimeSeriesName<TValues>`: the collection name the
/// conventions give `V`, the default name of its time series.
fn time_series_name<V: 'static>(session: &AdvancedSessionOperations) -> Result<String> {
    session
        .conventions
        .collection_name(&EntityType::of::<V>())?
        .ok_or_else(|| Error::invalid_argument("Value cannot be null. (Parameter 'name')"))
}

/// C#'s `TimeSeriesConfiguration.TimeSeriesRollupSeparator`.
const ROLLUP_SEPARATOR: char = '@';

/// Port of `IAsyncSessionDocumentTypedTimeSeries<TValues>`: a time series of a document whose
/// entries are read into a `V`. [`DocumentSession::typed_time_series_for`] makes one.
///
/// ```no_run
/// use ravendb_client::TimeSeriesValues;
///
/// #[derive(Debug, Default, TimeSeriesValues)]
/// struct HeartRate {
///     #[time_series_value(0)]
///     bpm: f64,
/// }
///
/// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// let at = "2024-01-01T08:00:00Z".parse().unwrap();
/// let mut session = store.open_session()?;
/// // the time series "HeartRates"
/// session
///     .typed_time_series_for::<HeartRate>("users/1", None)?
///     .append(at, &HeartRate { bpm: 72.0 })?;
/// session.save_changes().await?;
///
/// let mut session = store.open_session()?;
/// let mut heart_rate = session.typed_time_series_for::<HeartRate>("users/1", None)?;
/// let entries = heart_rate.get().await?.unwrap_or_default();
/// assert_eq!(entries[0].value.bpm, 72.0);
/// # Ok(())
/// # }
/// ```
pub struct SessionDocumentTypedTimeSeries<'s, V> {
    inner: TimeSeriesHandle<'s>,
    _values: PhantomData<fn() -> V>,
}

impl<'s, V: TimeSeriesValues + Send + 'static> SessionDocumentTypedTimeSeries<'s, V> {
    /// Port of `Append(timestamp, entry)`: adds an entry with the values of `value` on the
    /// next `save_changes`.
    pub fn append(&mut self, timestamp: DateTime<Utc>, value: &V) -> Result<()> {
        self.inner.append(timestamp, value.to_values(), None)
    }

    /// Port of `Append(timestamp, entry, tag)`.
    pub fn append_with_tag(
        &mut self,
        timestamp: DateTime<Utc>,
        value: &V,
        tag: impl Into<String>,
    ) -> Result<()> {
        self.inner
            .append(timestamp, value.to_values(), Some(tag.into()))
    }

    /// Port of `Append(TimeSeriesEntry<TValues>)`: appends a typed entry (its timestamp,
    /// value and tag).
    pub fn append_entry(&mut self, entry: &TypedTimeSeriesEntry<V>) -> Result<()> {
        self.inner
            .append(entry.timestamp, entry.value.to_values(), entry.tag.clone())
    }

    delete_methods!();

    /// Port of `GetAsync`: reads the entries as [`TypedTimeSeriesEntry<V>`].
    pub fn get(&mut self) -> TimeSeriesGetBuilder<'_, 's, TypedTimeSeriesEntry<V>> {
        TimeSeriesGetBuilder::new(&mut self.inner)
    }

    stream_method!(TypedTimeSeriesEntry<V>, "[`TypedTimeSeriesEntry<V>`]s,");
}

/// Port of `IAsyncSessionDocumentRollupTypedTimeSeries<TValues>`: a rollup time series
/// (`name@policy`) of a document, whose entries hold six aggregations of each value of `V`.
/// [`DocumentSession::time_series_rollup_for`] makes one.
///
/// ```no_run
/// use ravendb_client::TimeSeriesValues;
///
/// #[derive(Debug, Default, TimeSeriesValues)]
/// struct StockPrice {
///     #[time_series_value(0)]
///     close: f64,
/// }
///
/// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// let mut session = store.open_session()?;
/// // the time series "StockPrices@ByDay"
/// let mut by_day = session.time_series_rollup_for::<StockPrice>("companies/1", "ByDay", None)?;
/// for entry in by_day.get().await?.unwrap_or_default() {
///     println!("{}: max {}", entry.timestamp, entry.max().close);
/// }
/// # Ok(())
/// # }
/// ```
pub struct SessionDocumentRollupTypedTimeSeries<'s, V> {
    inner: TimeSeriesHandle<'s>,
    _values: PhantomData<fn() -> V>,
}

impl<'s, V: TimeSeriesValues + Send + 'static> SessionDocumentRollupTypedTimeSeries<'s, V> {
    /// Port of `Append(TimeSeriesRollupEntry<TValues>)`: appends a rollup entry (its six
    /// aggregations per value) on the next `save_changes`.
    pub fn append_rollup(&mut self, entry: &TimeSeriesRollupEntry<V>) -> Result<()> {
        self.inner
            .append(entry.timestamp, entry.values.clone(), entry.tag.clone())
    }

    /// Port of `Append(timestamp, entry, tag)`: appends the values of `value` as they are.
    pub fn append(&mut self, timestamp: DateTime<Utc>, value: &V) -> Result<()> {
        self.inner.append(timestamp, value.to_values(), None)
    }

    /// Port of `Append(TimeSeriesEntry<TValues>)`.
    pub fn append_entry(&mut self, entry: &TypedTimeSeriesEntry<V>) -> Result<()> {
        self.inner
            .append(entry.timestamp, entry.value.to_values(), entry.tag.clone())
    }

    delete_methods!();

    /// Port of `GetAsync`: reads the entries as [`TimeSeriesRollupEntry<V>`]. Fails if an
    /// entry isn't a rollup.
    pub fn get(&mut self) -> TimeSeriesGetBuilder<'_, 's, TimeSeriesRollupEntry<V>> {
        TimeSeriesGetBuilder::new(&mut self.inner)
    }

    stream_method!(
        TimeSeriesRollupEntry<V>,
        "[`TimeSeriesRollupEntry<V>`]s (an entry that isn't a rollup is an error item),"
    );
}

/// Port of `IAsyncSessionDocumentTypedIncrementalTimeSeries<TValues>`: an incremental time
/// series (`INC:` name) whose entries are read into a `V`.
/// [`DocumentSession::typed_incremental_time_series_for`] makes one.
pub struct SessionDocumentTypedIncrementalTimeSeries<'s, V> {
    inner: TimeSeriesHandle<'s>,
    _values: PhantomData<fn() -> V>,
}

impl<'s, V: TimeSeriesValues + Send + 'static> SessionDocumentTypedIncrementalTimeSeries<'s, V> {
    /// Port of `Increment(timestamp, entry)`: adds the values of `value` to the entry at
    /// `timestamp` on the next `save_changes`.
    pub fn increment(&mut self, timestamp: DateTime<Utc>, value: &V) -> Result<()> {
        self.inner.increment(timestamp, value.to_values())
    }

    /// Port of `Increment(entry)`: [`increment`](Self::increment) at the current time.
    pub fn increment_now(&mut self, value: &V) -> Result<()> {
        self.inner.increment(Utc::now(), value.to_values())
    }

    delete_methods!();

    /// Port of `GetAsync`: reads the entries as [`TypedTimeSeriesEntry<V>`].
    pub fn get(&mut self) -> TimeSeriesGetBuilder<'_, 's, TypedTimeSeriesEntry<V>> {
        TimeSeriesGetBuilder::new(&mut self.inner)
    }

    stream_method!(TypedTimeSeriesEntry<V>, "[`TypedTimeSeriesEntry<V>`]s,");
}

macro_rules! debug_impl {
    ($($ty:ident),*) => {$(
        impl<V> fmt::Debug for $ty<'_, V> {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.debug_struct(stringify!($ty))
                    .field("document_id", &self.inner.document_id)
                    .field("name", &self.inner.name)
                    .field("values", &std::any::type_name::<V>())
                    .finish_non_exhaustive()
            }
        }
    )*};
}
debug_impl!(
    SessionDocumentTypedTimeSeries,
    SessionDocumentRollupTypedTimeSeries,
    SessionDocumentTypedIncrementalTimeSeries
);

impl DocumentSession {
    /// Port of `TimeSeriesFor<TValues>(documentId, name)`: a time series of a document
    /// whose entries are read into a `V`. `name` defaults to the collection name the
    /// conventions give `V` (`HeartRate` → `HeartRates`).
    pub fn typed_time_series_for<V: TimeSeriesValues + Send + 'static>(
        &mut self,
        document_id: impl Into<String>,
        name: Option<&str>,
    ) -> Result<SessionDocumentTypedTimeSeries<'_, V>> {
        let name = match name {
            Some(name) => name.to_owned(),
            None => time_series_name::<V>(&self.advanced)?,
        };
        validate_time_series_name(&name)?;
        Ok(SessionDocumentTypedTimeSeries {
            inner: TimeSeriesHandle::for_id(&mut self.advanced, document_id.into(), name)?,
            _values: PhantomData,
        })
    }

    /// Port of `TimeSeriesFor<TValues>(entity, name)`.
    pub fn typed_time_series_for_entity<V: TimeSeriesValues + Send + 'static>(
        &mut self,
        doc: &Doc<impl Sized>,
        name: Option<&str>,
    ) -> Result<SessionDocumentTypedTimeSeries<'_, V>> {
        let name = match name {
            Some(name) => name.to_owned(),
            None => time_series_name::<V>(&self.advanced)?,
        };
        validate_time_series_name(&name)?;
        Ok(SessionDocumentTypedTimeSeries {
            inner: TimeSeriesHandle::for_entity(&mut self.advanced, doc, name)?,
            _values: PhantomData,
        })
    }

    /// Port of `TimeSeriesRollupFor<TValues>(documentId, policy, raw)`: the rollup time
    /// series `{raw}@{policy}` of a document, where `raw` (the raw time series) defaults to
    /// the collection name the conventions give `V`.
    pub fn time_series_rollup_for<V: TimeSeriesValues + Send + 'static>(
        &mut self,
        document_id: impl Into<String>,
        policy: &str,
        raw: Option<&str>,
    ) -> Result<SessionDocumentRollupTypedTimeSeries<'_, V>> {
        let raw = match raw {
            Some(raw) => raw.to_owned(),
            None => time_series_name::<V>(&self.advanced)?,
        };
        let name = format!("{raw}{ROLLUP_SEPARATOR}{policy}");
        Ok(SessionDocumentRollupTypedTimeSeries {
            inner: TimeSeriesHandle::for_id(&mut self.advanced, document_id.into(), name)?,
            _values: PhantomData,
        })
    }

    /// Port of `TimeSeriesRollupFor<TValues>(entity, policy, raw)`.
    pub fn time_series_rollup_for_entity<V: TimeSeriesValues + Send + 'static>(
        &mut self,
        doc: &Doc<impl Sized>,
        policy: &str,
        raw: Option<&str>,
    ) -> Result<SessionDocumentRollupTypedTimeSeries<'_, V>> {
        let raw = match raw {
            Some(raw) => raw.to_owned(),
            None => time_series_name::<V>(&self.advanced)?,
        };
        let name = format!("{raw}{ROLLUP_SEPARATOR}{policy}");
        Ok(SessionDocumentRollupTypedTimeSeries {
            inner: TimeSeriesHandle::for_entity(&mut self.advanced, doc, name)?,
            _values: PhantomData,
        })
    }

    /// Port of `IncrementalTimeSeriesFor<TValues>(documentId, name)`: an incremental time
    /// series whose entries are read into a `V`. `name` (which must start with `INC:`)
    /// defaults to the collection name the conventions give `V`, which fails the check.
    pub fn typed_incremental_time_series_for<V: TimeSeriesValues + Send + 'static>(
        &mut self,
        document_id: impl Into<String>,
        name: Option<&str>,
    ) -> Result<SessionDocumentTypedIncrementalTimeSeries<'_, V>> {
        let name = match name {
            Some(name) => name.to_owned(),
            None => time_series_name::<V>(&self.advanced)?,
        };
        validate_incremental_time_series_name(&name)?;
        Ok(SessionDocumentTypedIncrementalTimeSeries {
            inner: TimeSeriesHandle::for_id(&mut self.advanced, document_id.into(), name)?,
            _values: PhantomData,
        })
    }

    /// Port of `IncrementalTimeSeriesFor<TValues>(entity, name)`.
    pub fn typed_incremental_time_series_for_entity<V: TimeSeriesValues + Send + 'static>(
        &mut self,
        doc: &Doc<impl Sized>,
        name: Option<&str>,
    ) -> Result<SessionDocumentTypedIncrementalTimeSeries<'_, V>> {
        let name = match name {
            Some(name) => name.to_owned(),
            None => time_series_name::<V>(&self.advanced)?,
        };
        validate_incremental_time_series_name(&name)?;
        Ok(SessionDocumentTypedIncrementalTimeSeries {
            inner: TimeSeriesHandle::for_entity(&mut self.advanced, doc, name)?,
            _values: PhantomData,
        })
    }
}
