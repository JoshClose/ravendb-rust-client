//! Port of `Raven.Client.Documents.TimeSeries`: [`TimeSeriesOperations`], the store's helpers
//! for the time-series configuration of a database (`store.TimeSeries` in C#).

use crate::documents::DocumentStore;
use crate::documents::conventions::EntityType;
use crate::documents::operations::MaintenanceOperationExecutor;
use crate::documents::operations::time_series::{
    ConfigureRawTimeSeriesPolicyOperation, ConfigureTimeSeriesPolicyOperation,
    ConfigureTimeSeriesValueNamesOperation, ConfigureTimeSeriesValueNamesParameters,
    RawTimeSeriesPolicy, RemoveTimeSeriesPolicyOperation, TimeSeriesPolicy,
};
use crate::exceptions::{Error, Result};
use crate::util::TimeValue;
use std::any::Any;

impl DocumentStore {
    /// Port of `TimeSeries`: helpers that register value names and set rollup and retention
    /// policies on the store's database.
    pub fn time_series(&self) -> TimeSeriesOperations {
        TimeSeriesOperations::new(self)
    }
}

/// Port of `TimeSeriesOperations` (`Raven.Client/Documents/TimeSeries/TimeSeriesOperations.cs`):
/// shortcuts for the time-series maintenance operations of one database. The `…_for`
/// methods take the collection of an entity type (C#'s `<TCollection>` overloads), named by
/// the store's conventions.
///
/// ```no_run
/// use ravendb_client::util::TimeValue;
/// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// let time_series = store.time_series();
/// time_series
///     .set_policy("Users", "ByHour", TimeValue::from_hours(1), TimeValue::from_days(30))
///     .await?;
/// time_series.set_raw_policy("Users", TimeValue::from_days(7)).await?;
/// time_series.register("Users", "HeartRate", ["BPM"]).await?;
/// # Ok(())
/// # }
/// ```
///
/// `RegisterAsync<TCollection, TTimeSeriesEntry>`, which reads the value names from the
/// attributes of a typed entry, isn't ported yet; pass the names to
/// [`register`](Self::register).
#[derive(Debug, Clone)]
pub struct TimeSeriesOperations {
    store: DocumentStore,
    database: Option<String>,
    executor: MaintenanceOperationExecutor,
}

impl TimeSeriesOperations {
    /// Port of `TimeSeriesOperations(store)`: the helpers for the store's database.
    pub fn new(store: &DocumentStore) -> Self {
        Self {
            store: store.clone(),
            database: store.database().map(str::to_owned),
            executor: store.maintenance(),
        }
    }

    /// Port of `ForDatabase`: the same helpers for another database (the same instance when
    /// the name matches, ignoring case).
    pub fn for_database(&self, database: &str) -> Self {
        if self
            .database
            .as_deref()
            .is_some_and(|d| d.eq_ignore_ascii_case(database))
        {
            return self.clone();
        }
        Self {
            store: self.store.clone(),
            database: Some(database.to_owned()),
            executor: self.store.maintenance().for_database(database),
        }
    }

    /// The collection of `T`, as the conventions name it.
    fn collection_of<T: ?Sized + Any>(&self) -> Result<String> {
        self.store
            .conventions()
            .collection_name(&EntityType::of::<T>())?
            .ok_or_else(|| {
                Error::invalid_argument("Value cannot be null. (Parameter 'collection')")
            })
    }

    /// Port of `RegisterAsync(collection, name, valueNames)`: names the values of the time
    /// series `name` of `collection`, replacing earlier names.
    pub async fn register(
        &self,
        collection: &str,
        name: &str,
        value_names: impl IntoIterator<Item = impl Into<String>>,
    ) -> Result<()> {
        let parameters =
            ConfigureTimeSeriesValueNamesParameters::new(collection, name, value_names)
                .with_update(true);
        self.executor
            .send(ConfigureTimeSeriesValueNamesOperation::new(parameters)?)
            .await?;
        Ok(())
    }

    /// Port of `RegisterAsync<TCollection>(name, valueNames)`: [`register`](Self::register)
    /// for the collection of `T`.
    pub async fn register_for<T: ?Sized + Any>(
        &self,
        name: &str,
        value_names: impl IntoIterator<Item = impl Into<String>>,
    ) -> Result<()> {
        let collection = self.collection_of::<T>()?;
        self.register(&collection, name, value_names).await
    }

    /// Port of `SetPolicyAsync(collection, name, aggregation, retention)`: adds the rollup
    /// policy `name` to `collection`, or replaces it. Pass [`TimeValue::MAX_VALUE`] as
    /// `retention` to keep the rollups forever.
    pub async fn set_policy(
        &self,
        collection: &str,
        name: &str,
        aggregation: TimeValue,
        retention: TimeValue,
    ) -> Result<()> {
        let policy = TimeSeriesPolicy::new(name, aggregation, retention)?;
        self.executor
            .send(ConfigureTimeSeriesPolicyOperation::new(collection, policy))
            .await?;
        Ok(())
    }

    /// Port of `SetPolicyAsync<TCollection>`: [`set_policy`](Self::set_policy) for the
    /// collection of `T`.
    pub async fn set_policy_for<T: ?Sized + Any>(
        &self,
        name: &str,
        aggregation: TimeValue,
        retention: TimeValue,
    ) -> Result<()> {
        let collection = self.collection_of::<T>()?;
        self.set_policy(&collection, name, aggregation, retention)
            .await
    }

    /// Port of `SetRawPolicyAsync(collection, retention)`: keeps the time series of
    /// `collection` themselves for `retention`.
    pub async fn set_raw_policy(&self, collection: &str, retention: TimeValue) -> Result<()> {
        let policy = RawTimeSeriesPolicy::new(retention)?;
        self.executor
            .send(ConfigureRawTimeSeriesPolicyOperation::new(
                collection, policy,
            ))
            .await?;
        Ok(())
    }

    /// Port of `SetRawPolicyAsync<TCollection>`: [`set_raw_policy`](Self::set_raw_policy)
    /// for the collection of `T`.
    pub async fn set_raw_policy_for<T: ?Sized + Any>(&self, retention: TimeValue) -> Result<()> {
        let collection = self.collection_of::<T>()?;
        self.set_raw_policy(&collection, retention).await
    }

    /// Port of `RemovePolicyAsync(collection, name)`: removes the policy `name` of
    /// `collection` ([`RawTimeSeriesPolicy::POLICY_STRING`] is the raw policy).
    pub async fn remove_policy(&self, collection: &str, name: &str) -> Result<()> {
        self.executor
            .send(RemoveTimeSeriesPolicyOperation::new(collection, name))
            .await?;
        Ok(())
    }

    /// Port of `RemovePolicyAsync<TCollection>`: [`remove_policy`](Self::remove_policy) for
    /// the collection of `T`.
    pub async fn remove_policy_for<T: ?Sized + Any>(&self, name: &str) -> Result<()> {
        let collection = self.collection_of::<T>()?;
        self.remove_policy(&collection, name).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct User;

    fn store(database: &str) -> DocumentStore {
        DocumentStore::builder()
            .urls(["http://127.0.0.1:8080"])
            .database(database)
            .initialize()
            .unwrap()
    }

    #[test]
    fn for_database_keeps_or_switches_the_database() {
        let operations = store("db").time_series();
        assert_eq!(
            operations.for_database("DB").database.as_deref(),
            Some("db")
        );
        assert_eq!(
            operations.for_database("other").database.as_deref(),
            Some("other")
        );
    }

    #[test]
    fn typed_variants_use_the_conventions_collection() {
        let operations = store("db").time_series();
        assert_eq!(operations.collection_of::<User>().unwrap(), "Users");
    }

    #[tokio::test]
    async fn invalid_arguments_fail_before_sending() {
        let operations = store("db").time_series();
        assert!(matches!(
            operations
                .set_policy("Users", "", TimeValue::from_hours(1), TimeValue::MAX_VALUE)
                .await,
            Err(Error::InvalidArgument { .. })
        ));
        assert!(matches!(
            operations.set_raw_policy("Users", TimeValue::ZERO).await,
            Err(Error::InvalidArgument { .. })
        ));
        assert!(matches!(
            operations
                .register("Users", "HeartRate", Vec::<String>::new())
                .await,
            Err(Error::InvalidArgument { .. })
        ));
    }
}
