//! Cluster-wide transactions in the blocking session: [`ClusterTransactionOperations`].

use super::{AdvancedSessionOperations, Lazy};
use crate::blocking::forward_builder;
use crate::blocking::runtime::Runtime;
use crate::documents::session::{
    ClusterTransactionOperations as AsyncClusterTransactionOperations, CompareExchangeSessionValue,
    CompareExchangeValuesStartingWith as AsyncCompareExchangeValuesStartingWith,
    LazyClusterTransactionOperations as AsyncLazyClusterTransactionOperations,
};
use crate::exceptions::Result;
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::collections::HashMap;
use std::fmt;

/// Compare-exchange values by key, `None` for the keys that don't exist.
type ValueMap<T> = HashMap<String, Option<CompareExchangeSessionValue<T>>>;

/// The blocking form of [`crate::documents::session::ClusterTransactionOperations`]: from
/// [`AdvancedSessionOperations::cluster_transaction`] in a session opened with
/// [`TransactionMode::ClusterWide`](crate::documents::session::TransactionMode::ClusterWide).
///
/// ```no_run
/// # use ravendb_client::documents::session::{SessionOptions, TransactionMode};
/// # fn demo(store: ravendb_client::blocking::DocumentStore) -> ravendb_client::Result<()> {
/// let options = SessionOptions::new().transaction_mode(TransactionMode::ClusterWide);
/// let mut session = store.open_session_with(options)?;
/// session
///     .advanced()
///     .cluster_transaction()
///     .create_compare_exchange_value("emails/john@example.com", "users/1".to_owned())?;
/// session.save_changes()?;
/// # Ok(()) }
/// ```
pub struct ClusterTransactionOperations<'s> {
    inner: AsyncClusterTransactionOperations<'s>,
    runtime: &'s Runtime,
}

impl fmt::Debug for ClusterTransactionOperations<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.inner, f)
    }
}

impl ClusterTransactionOperations<'_> {
    /// Same as
    /// [`create_compare_exchange_value`](AsyncClusterTransactionOperations::create_compare_exchange_value)
    /// in the async API.
    pub fn create_compare_exchange_value<T>(
        &mut self,
        key: impl Into<String>,
        value: T,
    ) -> Result<CompareExchangeSessionValue<T>>
    where
        T: Serialize + DeserializeOwned + Send + Sync + 'static,
    {
        self.inner.create_compare_exchange_value(key, value)
    }

    /// Same as
    /// [`delete_compare_exchange_value`](AsyncClusterTransactionOperations::delete_compare_exchange_value)
    /// in the async API.
    pub fn delete_compare_exchange_value(
        &mut self,
        key: impl Into<String>,
        index: i64,
    ) -> Result<()> {
        self.inner.delete_compare_exchange_value(key, index)
    }

    /// Same as
    /// [`delete_tracked_compare_exchange_value`](AsyncClusterTransactionOperations::delete_tracked_compare_exchange_value)
    /// in the async API.
    pub fn delete_tracked_compare_exchange_value<T>(
        &mut self,
        value: &CompareExchangeSessionValue<T>,
    ) -> Result<()> {
        self.inner.delete_tracked_compare_exchange_value(value)
    }

    /// Same as
    /// [`get_compare_exchange_value`](AsyncClusterTransactionOperations::get_compare_exchange_value)
    /// in the async API.
    pub fn get_compare_exchange_value<T>(
        &mut self,
        key: impl Into<String>,
    ) -> Result<Option<CompareExchangeSessionValue<T>>>
    where
        T: Serialize + DeserializeOwned + Send + Sync + 'static,
    {
        self.runtime
            .block_on(self.inner.get_compare_exchange_value(key))
    }

    /// Same as
    /// [`get_compare_exchange_values`](AsyncClusterTransactionOperations::get_compare_exchange_values)
    /// in the async API.
    pub fn get_compare_exchange_values<T, I, S>(&mut self, keys: I) -> Result<ValueMap<T>>
    where
        T: Serialize + DeserializeOwned + Send + Sync + 'static,
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.runtime
            .block_on(self.inner.get_compare_exchange_values(keys))
    }

    /// Same as
    /// [`get_compare_exchange_values_starting_with`](AsyncClusterTransactionOperations::get_compare_exchange_values_starting_with)
    /// in the async API; finish with `wait()`.
    pub fn get_compare_exchange_values_starting_with<T>(
        &mut self,
        prefix: impl Into<String>,
    ) -> CompareExchangeValuesStartingWith<'_, T>
    where
        T: Serialize + DeserializeOwned + Send + Sync + 'static,
    {
        CompareExchangeValuesStartingWith {
            inner: self.inner.get_compare_exchange_values_starting_with(prefix),
            runtime: self.runtime,
        }
    }

    /// Same as [`lazily`](AsyncClusterTransactionOperations::lazily) in the async API.
    pub fn lazily(&mut self) -> LazyClusterTransactionOperations<'_> {
        LazyClusterTransactionOperations {
            inner: self.inner.lazily(),
        }
    }

    /// Same as [`is_tracked`](AsyncClusterTransactionOperations::is_tracked) in the async API.
    pub fn is_tracked(&mut self, key: &str) -> Result<bool> {
        self.inner.is_tracked(key)
    }

    /// Same as
    /// [`number_of_tracked_compare_exchange_values`](AsyncClusterTransactionOperations::number_of_tracked_compare_exchange_values)
    /// in the async API.
    pub fn number_of_tracked_compare_exchange_values(&self) -> usize {
        self.inner.number_of_tracked_compare_exchange_values()
    }
}

/// The blocking form of [`crate::documents::session::CompareExchangeValuesStartingWith`];
/// finish it with [`wait`](Self::wait).
#[must_use = "a load does nothing until it is waited for"]
pub struct CompareExchangeValuesStartingWith<'s, T> {
    inner: AsyncCompareExchangeValuesStartingWith<'s, T>,
    runtime: &'s Runtime,
}

impl<T> fmt::Debug for CompareExchangeValuesStartingWith<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.inner, f)
    }
}

impl<T> CompareExchangeValuesStartingWith<'_, T>
where
    T: Serialize + DeserializeOwned + Send + Sync + 'static,
{
    forward_builder!(AsyncCompareExchangeValuesStartingWith {
        fn start(start: i32);
        fn page_size(page_size: i32);
    });

    /// Loads the values (awaiting the async builder).
    pub fn wait(self) -> Result<ValueMap<T>> {
        self.runtime.block_on(self.inner)
    }
}

/// The blocking form of [`crate::documents::session::LazyClusterTransactionOperations`].
pub struct LazyClusterTransactionOperations<'s> {
    inner: AsyncLazyClusterTransactionOperations<'s>,
}

impl fmt::Debug for LazyClusterTransactionOperations<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.inner, f)
    }
}

impl LazyClusterTransactionOperations<'_> {
    /// Same as
    /// [`get_compare_exchange_value`](AsyncLazyClusterTransactionOperations::get_compare_exchange_value)
    /// in the async API.
    pub fn get_compare_exchange_value<T>(
        self,
        key: impl Into<String>,
    ) -> Lazy<Option<CompareExchangeSessionValue<T>>>
    where
        T: Serialize + DeserializeOwned + Send + Sync + 'static,
    {
        Lazy::new(self.inner.get_compare_exchange_value(key))
    }

    /// Same as
    /// [`get_compare_exchange_value_with`](AsyncLazyClusterTransactionOperations::get_compare_exchange_value_with)
    /// in the async API.
    pub fn get_compare_exchange_value_with<T, F>(
        self,
        key: impl Into<String>,
        on_eval: F,
    ) -> Lazy<Option<CompareExchangeSessionValue<T>>>
    where
        T: Serialize + DeserializeOwned + Send + Sync + 'static,
        F: FnOnce(&Option<CompareExchangeSessionValue<T>>) + Send + 'static,
    {
        Lazy::new(self.inner.get_compare_exchange_value_with(key, on_eval))
    }

    /// Same as
    /// [`get_compare_exchange_values`](AsyncLazyClusterTransactionOperations::get_compare_exchange_values)
    /// in the async API.
    pub fn get_compare_exchange_values<T, I, S>(self, keys: I) -> Lazy<ValueMap<T>>
    where
        T: Serialize + DeserializeOwned + Send + Sync + 'static,
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Lazy::new(self.inner.get_compare_exchange_values(keys))
    }

    /// Same as
    /// [`get_compare_exchange_values_with`](AsyncLazyClusterTransactionOperations::get_compare_exchange_values_with)
    /// in the async API.
    pub fn get_compare_exchange_values_with<T, I, S, F>(
        self,
        keys: I,
        on_eval: F,
    ) -> Lazy<ValueMap<T>>
    where
        T: Serialize + DeserializeOwned + Send + Sync + 'static,
        I: IntoIterator<Item = S>,
        S: Into<String>,
        F: FnOnce(&ValueMap<T>) + Send + 'static,
    {
        Lazy::new(self.inner.get_compare_exchange_values_with(keys, on_eval))
    }
}

/// Cluster-wide transactions.
impl AdvancedSessionOperations {
    /// Same as
    /// [`cluster_transaction`](crate::documents::session::AdvancedSessionOperations::cluster_transaction)
    /// in the async API.
    pub fn cluster_transaction(&mut self) -> ClusterTransactionOperations<'_> {
        let (inner, runtime) = self.parts();
        ClusterTransactionOperations {
            inner: inner.advanced().cluster_transaction(),
            runtime,
        }
    }
}
