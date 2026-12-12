//! The blocking form of [`crate::documents::time_series`]: [`TimeSeriesOperations`].

use crate::blocking::runtime::Runtime;
use crate::documents::operations::time_series::TimeSeriesValues;
use crate::documents::session::Document;
use crate::documents::time_series::TimeSeriesOperations as AsyncTimeSeriesOperations;
use crate::exceptions::Result;
use crate::util::TimeValue;
use std::any::Any;

/// The blocking form of [`crate::documents::time_series::TimeSeriesOperations`]: registers
/// time-series value names and sets rollup and retention policies; from
/// [`DocumentStore::time_series`](super::DocumentStore::time_series).
#[derive(Debug, Clone)]
pub struct TimeSeriesOperations {
    inner: AsyncTimeSeriesOperations,
    runtime: Runtime,
}

impl TimeSeriesOperations {
    pub(crate) fn new(inner: AsyncTimeSeriesOperations, runtime: Runtime) -> Self {
        Self { inner, runtime }
    }

    /// Same as [`for_database`](AsyncTimeSeriesOperations::for_database) in the async API.
    pub fn for_database(&self, database: &str) -> Self {
        Self::new(self.inner.for_database(database), self.runtime.clone())
    }

    /// Same as [`register`](AsyncTimeSeriesOperations::register) in the async API.
    pub fn register(
        &self,
        collection: &str,
        name: &str,
        value_names: impl IntoIterator<Item = impl Into<String>>,
    ) -> Result<()> {
        self.runtime
            .block_on(self.inner.register(collection, name, value_names))
    }

    /// Same as [`register_for`](AsyncTimeSeriesOperations::register_for) in the async API.
    pub fn register_for<T: ?Sized + Any>(
        &self,
        name: &str,
        value_names: impl IntoIterator<Item = impl Into<String>>,
    ) -> Result<()> {
        self.runtime
            .block_on(self.inner.register_for::<T>(name, value_names))
    }

    /// Same as [`register_type`](AsyncTimeSeriesOperations::register_type) in the async API.
    pub fn register_type<C: Document, V: TimeSeriesValues + 'static>(
        &self,
        name: Option<&str>,
    ) -> Result<()> {
        self.runtime
            .block_on(self.inner.register_type::<C, V>(name))
    }

    /// Same as [`set_policy`](AsyncTimeSeriesOperations::set_policy) in the async API.
    pub fn set_policy(
        &self,
        collection: &str,
        name: &str,
        aggregation: TimeValue,
        retention: TimeValue,
    ) -> Result<()> {
        self.runtime.block_on(
            self.inner
                .set_policy(collection, name, aggregation, retention),
        )
    }

    /// Same as [`set_policy_for`](AsyncTimeSeriesOperations::set_policy_for) in the async API.
    pub fn set_policy_for<T: ?Sized + Any>(
        &self,
        name: &str,
        aggregation: TimeValue,
        retention: TimeValue,
    ) -> Result<()> {
        self.runtime
            .block_on(self.inner.set_policy_for::<T>(name, aggregation, retention))
    }

    /// Same as [`set_raw_policy`](AsyncTimeSeriesOperations::set_raw_policy) in the async API.
    pub fn set_raw_policy(&self, collection: &str, retention: TimeValue) -> Result<()> {
        self.runtime
            .block_on(self.inner.set_raw_policy(collection, retention))
    }

    /// Same as [`set_raw_policy_for`](AsyncTimeSeriesOperations::set_raw_policy_for) in the
    /// async API.
    pub fn set_raw_policy_for<T: ?Sized + Any>(&self, retention: TimeValue) -> Result<()> {
        self.runtime
            .block_on(self.inner.set_raw_policy_for::<T>(retention))
    }

    /// Same as [`remove_policy`](AsyncTimeSeriesOperations::remove_policy) in the async API.
    pub fn remove_policy(&self, collection: &str, name: &str) -> Result<()> {
        self.runtime
            .block_on(self.inner.remove_policy(collection, name))
    }

    /// Same as [`remove_policy_for`](AsyncTimeSeriesOperations::remove_policy_for) in the
    /// async API.
    pub fn remove_policy_for<T: ?Sized + Any>(&self, name: &str) -> Result<()> {
        self.runtime
            .block_on(self.inner.remove_policy_for::<T>(name))
    }
}
