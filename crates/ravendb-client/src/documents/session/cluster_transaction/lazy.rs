//! Port of `ILazyClusterTransactionOperations` (in `ClusterTransactionSession.cs`),
//! `Raven.Client/Documents/Session/Operations/Lazy/LazyGetCompareExchangeValueOperation.cs`
//! and `LazyGetCompareExchangeValuesOperation.cs`: compare-exchange reads deferred to the
//! session's next multi-get.

use super::CompareExchangeSessionValue;
use crate::documents::commands::multi_get::{GetRequest, GetResponse};
use crate::documents::operations::compare_exchange::{CompareExchangeValue, get_value, get_values};
use crate::documents::session::in_memory_document_session_operations::id_key;
use crate::documents::session::operations::lazy::{LazyOperation, LazySlot, OnEval};
use crate::documents::session::{AdvancedSessionOperations, Lazy};
use crate::exceptions::{Error, Result};
use crate::util::escape_data_string;
use http::Method;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::Arc;

/// The values of a lazy read of several keys.
type ValueMap<T> = HashMap<String, Option<CompareExchangeSessionValue<T>>>;

/// Port of `ILazyClusterTransactionOperations`: compare-exchange reads that run with the
/// session's other lazy operations, in one request. Get it from
/// [`ClusterTransactionOperations::lazily`](super::ClusterTransactionOperations::lazily).
///
/// ```no_run
/// # use ravendb_client::documents::session::{SessionOptions, TransactionMode};
/// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// let options = SessionOptions::new().transaction_mode(TransactionMode::ClusterWide);
/// let mut session = store.open_session_with(options)?;
/// let email = session
///     .advanced()
///     .cluster_transaction()
///     .lazily()
///     .get_compare_exchange_value::<String>("emails/john@example.com");
/// let user = session.advanced().lazily().load::<serde_json::Value>("users/1");
/// let email = email.value(&mut session).await?; // one request reads both
/// let user = user.value(&mut session).await?;
/// # Ok(()) }
/// ```
pub struct LazyClusterTransactionOperations<'s> {
    pub(crate) session: &'s mut AdvancedSessionOperations,
}

impl fmt::Debug for LazyClusterTransactionOperations<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LazyClusterTransactionOperations")
            .finish_non_exhaustive()
    }
}

impl LazyClusterTransactionOperations<'_> {
    /// Port of `Lazily.GetCompareExchangeValue<T>(key)`: the value of `key` (`None` if there is
    /// none). A value the session tracks is returned without a request.
    pub fn get_compare_exchange_value<T>(
        self,
        key: impl Into<String>,
    ) -> Lazy<Option<CompareExchangeSessionValue<T>>>
    where
        T: Serialize + DeserializeOwned + Send + Sync + 'static,
    {
        self.value_internal(key.into(), None)
    }

    /// Port of `Lazily.GetCompareExchangeValue<T>(key, onEval)`:
    /// [`get_compare_exchange_value`](Self::get_compare_exchange_value), calling `on_eval` with
    /// the result when the lazy operations run.
    pub fn get_compare_exchange_value_with<T, F>(
        self,
        key: impl Into<String>,
        on_eval: F,
    ) -> Lazy<Option<CompareExchangeSessionValue<T>>>
    where
        T: Serialize + DeserializeOwned + Send + Sync + 'static,
        F: FnOnce(&Option<CompareExchangeSessionValue<T>>) + Send + 'static,
    {
        self.value_internal(key.into(), Some(Box::new(on_eval)))
    }

    fn value_internal<T>(
        self,
        key: String,
        on_eval: Option<OnEval<Option<CompareExchangeSessionValue<T>>>>,
    ) -> Lazy<Option<CompareExchangeSessionValue<T>>>
    where
        T: Serialize + DeserializeOwned + Send + Sync + 'static,
    {
        let session = self.session;
        if let Err(error) = session.assert_cluster_wide() {
            return failed(session, error);
        }
        let slot = LazySlot::new();
        if let Some(on_eval) = on_eval {
            slot.set_on_eval(on_eval);
        }
        let operation = LazyGetCompareExchangeValueOperation {
            key,
            slot: Arc::clone(&slot),
            requires_retry: false,
        };
        session.add_lazy_operation(Box::new(operation), slot)
    }

    /// Port of `Lazily.GetCompareExchangeValues<T>(keys)`: each key with its value (`None` for
    /// keys without one). Only keys the session doesn't track are requested.
    pub fn get_compare_exchange_values<T, I, S>(self, keys: I) -> Lazy<ValueMap<T>>
    where
        T: Serialize + DeserializeOwned + Send + Sync + 'static,
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.values_internal(keys.into_iter().map(Into::into).collect(), None)
    }

    /// Port of `Lazily.GetCompareExchangeValues<T>(keys, onEval)`:
    /// [`get_compare_exchange_values`](Self::get_compare_exchange_values), calling `on_eval`
    /// with the result when the lazy operations run.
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
        self.values_internal(
            keys.into_iter().map(Into::into).collect(),
            Some(Box::new(on_eval)),
        )
    }

    fn values_internal<T>(
        self,
        keys: Vec<String>,
        on_eval: Option<OnEval<ValueMap<T>>>,
    ) -> Lazy<ValueMap<T>>
    where
        T: Serialize + DeserializeOwned + Send + Sync + 'static,
    {
        let session = self.session;
        if let Err(error) = session.assert_cluster_wide() {
            return failed(session, error);
        }
        if keys.is_empty() {
            return failed(
                session,
                Error::invalid_argument("Value cannot be null. (Parameter 'keys')"),
            );
        }
        let slot = LazySlot::new();
        if let Some(on_eval) = on_eval {
            slot.set_on_eval(on_eval);
        }
        let operation = LazyGetCompareExchangeValuesOperation {
            keys,
            slot: Arc::clone(&slot),
            requires_retry: false,
        };
        session.add_lazy_operation(Box::new(operation), slot)
    }
}

/// A lazy value that fails with `error` when asked for (C# throws when the operation is
/// created).
fn failed<T: Send + 'static>(session: &AdvancedSessionOperations, error: Error) -> Lazy<T> {
    Lazy::deferred(session, move |_| Box::pin(async move { Err(error) }))
}

/// Port of `LazyGetCompareExchangeValueOperation<T>`.
struct LazyGetCompareExchangeValueOperation<T> {
    key: String,
    slot: Arc<LazySlot<Option<CompareExchangeSessionValue<T>>>>,
    requires_retry: bool,
}

impl<T> LazyOperation for LazyGetCompareExchangeValueOperation<T>
where
    T: Serialize + DeserializeOwned + Send + Sync + 'static,
{
    fn create_request(
        &mut self,
        session: &mut AdvancedSessionOperations,
    ) -> Result<Option<GetRequest>> {
        if let Some(value) = session.cluster_session.value_from_session::<T>(&self.key)? {
            self.slot.set(value);
            return Ok(None);
        }
        Ok(Some(
            GetRequest::new("/cmpxchg")
                .method(Method::GET)
                .query(format!("?key={}", escape_data_string(&self.key))),
        ))
    }

    fn handle_response(
        &mut self,
        session: &mut AdvancedSessionOperations,
        response: &GetResponse,
    ) -> Result<()> {
        if response.force_retry {
            self.requires_retry = true;
            return Ok(());
        }
        self.requires_retry = false;
        let no_tracking = session.no_tracking;
        let state = &mut session.cluster_session;
        if let Some(result) = &response.result {
            let value = get_value::<Value>(Some(result.get().as_bytes()))?;
            if no_tracking {
                let value = match value {
                    Some(value) => state.register_value(value, true)?.get_value::<T>()?,
                    None => None,
                };
                self.slot.set(value);
                return Ok(());
            }
            if let Some(value) = value {
                state.register_value(value, false)?;
            }
        }
        if !state.is_tracked(&self.key)? {
            state.register_missing(&self.key, no_tracking);
        }
        let value = state.value_from_session::<T>(&self.key)?.flatten();
        self.slot.set(value);
        Ok(())
    }

    fn requires_retry(&self) -> bool {
        self.requires_retry
    }
}

/// Port of `LazyGetCompareExchangeValuesOperation<T>` (by keys; C#'s `startsWith` form has no
/// public API in 6.2).
struct LazyGetCompareExchangeValuesOperation<T> {
    keys: Vec<String>,
    slot: Arc<LazySlot<ValueMap<T>>>,
    requires_retry: bool,
}

impl<T> LazyOperation for LazyGetCompareExchangeValuesOperation<T>
where
    T: Serialize + DeserializeOwned + Send + Sync + 'static,
{
    fn create_request(
        &mut self,
        session: &mut AdvancedSessionOperations,
    ) -> Result<Option<GetRequest>> {
        let mut query: Option<String> = None;
        let mut seen = HashSet::new();
        for key in &self.keys {
            if session.cluster_session.is_tracked(key)? || !seen.insert(id_key(key)) {
                continue;
            }
            let query = query.get_or_insert_with(|| "?".to_owned());
            query.push_str("&key=");
            query.push_str(&escape_data_string(key));
        }
        let Some(query) = query else {
            let (values, _) = session
                .cluster_session
                .values_from_session::<T>(&self.keys)?;
            self.slot.set(values);
            return Ok(None);
        };
        Ok(Some(
            GetRequest::new("/cmpxchg").method(Method::GET).query(query),
        ))
    }

    fn handle_response(
        &mut self,
        session: &mut AdvancedSessionOperations,
        response: &GetResponse,
    ) -> Result<()> {
        if response.force_retry {
            self.requires_retry = true;
            return Ok(());
        }
        self.requires_retry = false;
        let no_tracking = session.no_tracking;
        let state = &mut session.cluster_session;
        if let Some(result) = &response.result {
            let values = get_values::<Value>(Some(result.get().as_bytes()))?;
            if no_tracking {
                let mut by_key: HashMap<String, CompareExchangeValue<Value>> = values
                    .into_values()
                    .map(|value| (id_key(&value.key), value))
                    .collect();
                let mut results = HashMap::new();
                for key in &self.keys {
                    let value = match by_key.remove(&id_key(key)) {
                        Some(value) => state.register_value(value, true)?.get_value::<T>()?,
                        None => None,
                    };
                    results.insert(key.clone(), value);
                }
                self.slot.set(results);
                return Ok(());
            }
            for value in values.into_values() {
                state.register_value(value, false)?;
            }
        }
        for key in &self.keys {
            if !state.is_tracked(key)? {
                state.register_missing(key, no_tracking);
            }
        }
        let (values, _) = state.values_from_session::<T>(&self.keys)?;
        self.slot.set(values);
        Ok(())
    }

    fn requires_retry(&self) -> bool {
        self.requires_retry
    }
}
