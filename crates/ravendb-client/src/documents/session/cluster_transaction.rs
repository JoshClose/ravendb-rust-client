//! Port of `Raven.Client/Documents/Session/ClusterTransactionSession.cs`
//! (`ClusterTransactionOperationsBase`, `ClusterTransactionOperations` and
//! `ClusterTransactionOperationsAsync`, merged) and of the cluster parts of
//! `InMemoryDocumentSessionOperations.cs` and `BatchOperation.cs`: compare-exchange values
//! tracked by a cluster-wide session, and the atomic guards of its documents.
//!
//! `CmpXchg.cs` (`CmpXchg.Value(key)`, a marker for LINQ queries and patches) is not ported:
//! LINQ isn't. Queries (Phase 3) read compare-exchange values with RQL's `cmpxchg()` and
//! register included values through [`AdvancedSessionOperations::register_compare_exchange_includes`].

mod lazy;
mod session_value;

pub use lazy::LazyClusterTransactionOperations;
pub use session_value::CompareExchangeSessionValue;

use self::session_value::{CompareExchangeValueState, SessionValue};
use crate::constants::compare_exchange::RVN_ATOMIC_PREFIX;
use crate::documents::commands::batches::{CommandData, CommandType};
use crate::documents::operations::compare_exchange::{
    CompareExchangeValue, GetCompareExchangeValueCommand, GetCompareExchangeValuesCommand,
    get_single_value,
};
use crate::documents::session::AdvancedSessionOperations;
use crate::documents::session::TransactionMode;
use crate::documents::session::in_memory_document_session_operations::{
    CommandSlot, SaveChangesData, id_key,
};
use crate::exceptions::{Error, Result};
use crate::http::RavenCommand;
use futures_util::future::BoxFuture;
use indexmap::IndexMap;
use indexmap::map::Entry;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::future::{Future, IntoFuture};
use std::marker::PhantomData;
use std::sync::Arc;

/// The values of a read of several keys: each key with its value (`None` for keys without
/// one).
type ValueMap<T> = HashMap<String, Option<CompareExchangeSessionValue<T>>>;

/// The cluster-transaction state of a session: the fields of C#'s
/// `ClusterTransactionOperationsBase`. Keys compare case-insensitively, as in C#.
#[derive(Debug, Default)]
pub(crate) struct ClusterTransactionState {
    /// C#'s `_state`, in the order the values were first tracked (the order `save_changes`
    /// sends their commands in).
    values: IndexMap<String, SessionValue>,
    /// C#'s `_compareExchangeIncludes`: values the server included, tracked on first use.
    includes: HashMap<String, CompareExchangeValue<Value>>,
    /// C#'s `_missingDocumentsToAtomicGuardIndex`: the change vectors of the atomic guards
    /// of documents that don't exist, by document id.
    missing_atomic_guards: HashMap<String, String>,
}

/// A value registered by the session: tracked, or (in a no-tracking session) not.
pub(crate) enum Registered<'a> {
    Tracked(&'a mut SessionValue),
    Untracked(Box<SessionValue>),
}

impl Registered<'_> {
    fn get_value<T>(self) -> Result<Option<CompareExchangeSessionValue<T>>>
    where
        T: Serialize + DeserializeOwned + Send + Sync + 'static,
    {
        match self {
            Registered::Tracked(value) => value.get_value(),
            Registered::Untracked(mut value) => value.get_value(),
        }
    }
}

/// Port of `ClusterWideTransactionHelper.IsAtomicGuardKey`.
fn is_atomic_guard_key(key: &str) -> bool {
    key.get(..RVN_ATOMIC_PREFIX.len())
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(RVN_ATOMIC_PREFIX))
}

/// Port of `AssertNotAtomicGuard`.
fn assert_not_atomic_guard(key: &str) -> Result<()> {
    if is_atomic_guard_key(key) {
        return Err(Error::invalid_operation(format!(
            "'{key}' is an atomic guard and you cannot load it via the session"
        )));
    }
    Ok(())
}

/// The error of cluster-transaction operations in a session that isn't cluster-wide (C#'s
/// `ClusterTransactionOperationsBase` constructor).
pub(crate) fn not_cluster_wide() -> Error {
    Error::invalid_operation(
        "This function is part of cluster transaction session, in order to use it you have to open the Session with 'ClusterWide' option.",
    )
}

impl ClusterTransactionState {
    /// Port of `TryGetCompareExchangeValueFromSession`: the tracked value of `key`, tracking an
    /// included one on first use.
    fn tracked(&mut self, key: &str) -> Result<Option<&mut SessionValue>> {
        let lower = id_key(key);
        if !self.values.contains_key(&lower) {
            let Some(include) = self.includes.remove(&lower) else {
                return Ok(None);
            };
            assert_not_atomic_guard(&include.key)?;
            self.values
                .insert(lower.clone(), SessionValue::from_server(&include));
        }
        Ok(self.values.get_mut(&lower))
    }

    /// Port of `IsTracked`.
    pub(crate) fn is_tracked(&mut self, key: &str) -> Result<bool> {
        Ok(self.tracked(key)?.is_some())
    }

    /// The tracked value of `key`, or a new one in state `None` (C#'s
    /// `_state[key] = new CompareExchangeSessionValue(key, 0, None)`).
    fn tracked_or_new(&mut self, key: &str) -> Result<&mut SessionValue> {
        self.tracked(key)?;
        Ok(self
            .values
            .entry(id_key(key))
            .or_insert_with(|| SessionValue::new(key, 0, CompareExchangeValueState::None)))
    }

    /// Port of `GetCompareExchangeValueFromSessionInternal`: `None` when `key` isn't
    /// tracked, otherwise the value (`Some(None)` for a value known not to exist).
    pub(crate) fn value_from_session<T>(
        &mut self,
        key: &str,
    ) -> Result<Option<Option<CompareExchangeSessionValue<T>>>>
    where
        T: Serialize + DeserializeOwned + Send + Sync + 'static,
    {
        match self.tracked(key)? {
            Some(value) => Ok(Some(value.get_value()?)),
            None => Ok(None),
        }
    }

    /// Port of `GetCompareExchangeValuesFromSessionInternal`: the values of the tracked keys,
    /// and the keys that aren't tracked (each once).
    pub(crate) fn values_from_session<T>(
        &mut self,
        keys: &[String],
    ) -> Result<(ValueMap<T>, Vec<String>)>
    where
        T: Serialize + DeserializeOwned + Send + Sync + 'static,
    {
        let mut results = HashMap::new();
        let mut not_tracked = Vec::new();
        let mut seen = HashSet::new();
        for key in keys {
            match self.tracked(key)? {
                Some(value) => {
                    results.insert(key.clone(), value.get_value()?);
                }
                None => {
                    if seen.insert(id_key(key)) {
                        not_tracked.push(key.clone());
                    }
                }
            }
        }
        Ok((results, not_tracked))
    }

    /// Port of `RegisterMissingCompareExchangeValue`.
    pub(crate) fn register_missing(&mut self, key: &str, no_tracking: bool) -> Registered<'_> {
        let value = SessionValue::new(key, -1, CompareExchangeValueState::Missing);
        if no_tracking {
            return Registered::Untracked(Box::new(value));
        }
        match self.values.entry(id_key(key)) {
            Entry::Occupied(mut entry) => {
                entry.insert(value);
                Registered::Tracked(entry.into_mut())
            }
            Entry::Vacant(entry) => Registered::Tracked(entry.insert(value)),
        }
    }

    /// Port of `RegisterCompareExchangeValue`.
    pub(crate) fn register_value(
        &mut self,
        value: CompareExchangeValue<Value>,
        no_tracking: bool,
    ) -> Result<Registered<'_>> {
        assert_not_atomic_guard(&value.key)?;
        if no_tracking {
            return Ok(Registered::Untracked(Box::new(SessionValue::from_server(
                &value,
            ))));
        }
        let lower = id_key(&value.key);
        self.includes.remove(&lower);
        match self.values.entry(lower) {
            Entry::Occupied(entry) => {
                let tracked = entry.into_mut();
                tracked.update_value(&value)?;
                Ok(Registered::Tracked(tracked))
            }
            Entry::Vacant(entry) => Ok(Registered::Tracked(
                entry.insert(SessionValue::from_server(&value)),
            )),
        }
    }

    /// Port of `RegisterCompareExchangeIncludes` (after its `NoTracking` check): `values` is
    /// the `CompareExchangeValueIncludes` object of a load or query result.
    fn register_includes(
        &mut self,
        values: &Value,
        including_missing_atomic_guards: bool,
    ) -> Result<()> {
        let Value::Object(values) = values else {
            return Ok(());
        };
        for item in values.values() {
            let Some(value) = get_single_value::<Value>(item)? else {
                continue;
            };
            if including_missing_atomic_guards
                && is_atomic_guard_key(&value.key)
                && let Some(change_vector) = &value.change_vector
            {
                // Port of `ClusterWideTransactionHelper.ExtractDocumentIdFromAtomicGuard`.
                let id = &value.key[RVN_ATOMIC_PREFIX.len()..];
                self.missing_atomic_guards
                    .insert(id_key(id), change_vector.clone());
                continue;
            }
            assert_not_atomic_guard(&value.key)?;
            let lower = id_key(&value.key);
            if value.index < 0 {
                // Port of `RegisterMissingCompareExchangeInclude`.
                let missing = CompareExchangeValue {
                    key: value.key,
                    index: -1,
                    value: None,
                    change_vector: None,
                    metadata: None,
                };
                self.includes.insert(lower, missing);
            } else {
                self.includes.insert(lower, value);
            }
        }
        Ok(())
    }

    /// Port of `PrepareCompareExchangeEntities` (the loop): the commands of the values that
    /// changed, in the order the values were tracked.
    fn commands(&mut self) -> Result<Vec<Box<dyn CommandData>>> {
        let mut commands = Vec::new();
        for value in self.values.values_mut() {
            if let Some(command) = value.command()? {
                commands.push(command);
            }
        }
        Ok(commands)
    }

    /// Port of `UpdateState`.
    fn update_state(&mut self, key: &str, index: i64) -> Result<()> {
        if let Some(value) = self.tracked(key)? {
            value.update_state(index);
        }
        Ok(())
    }
}

impl AdvancedSessionOperations {
    /// Port of `Advanced.ClusterTransaction`: the compare-exchange values of a cluster-wide
    /// session.
    ///
    /// The operations fail with [`Error::InvalidOperation`] unless the session was opened with
    /// [`TransactionMode::ClusterWide`].
    pub fn cluster_transaction(&mut self) -> ClusterTransactionOperations<'_> {
        ClusterTransactionOperations { session: self }
    }

    pub(crate) fn assert_cluster_wide(&self) -> Result<()> {
        if self.transaction_mode == TransactionMode::ClusterWide {
            Ok(())
        } else {
            Err(not_cluster_wide())
        }
    }

    /// Port of `ClusterTransactionOperationsBase.RegisterCompareExchangeIncludes`: the
    /// compare-exchange values a load (or a query, with `including_missing_atomic_guards`
    /// off) included. In a cluster-wide load, the atomic guards of missing documents give the
    /// change vectors new documents with those ids are stored with.
    pub(crate) fn register_compare_exchange_includes(
        &mut self,
        values: Option<&Value>,
        including_missing_atomic_guards: bool,
    ) -> Result<()> {
        if self.no_tracking {
            return Ok(());
        }
        match values {
            Some(values) => self
                .cluster_session
                .register_includes(values, including_missing_atomic_guards),
            None => Ok(()),
        }
    }

    /// Port of `BatchOperation.HandleCompareExchangePut`/`Delete`
    /// (`HandleCompareExchangeInternal`): the saved value's new index.
    pub(crate) fn handle_compare_exchange_batch_result(
        &mut self,
        command_type: &CommandType,
        batch_result: &Map<String, Value>,
    ) -> Result<()> {
        let missing = |field: &str| {
            Error::invalid_operation(format!(
                "{} response is invalid. Field '{field}' is missing.",
                command_type.as_str()
            ))
        };
        let key = batch_result
            .get("Key")
            .and_then(Value::as_str)
            .ok_or_else(|| missing("Key"))?;
        let index = batch_result
            .get("Index")
            .and_then(Value::as_i64)
            .ok_or_else(|| missing("Index"))?;
        self.cluster_session.update_state(key, index)
    }

    /// Port of `InMemoryDocumentSessionOperations.PrepareCompareExchangeEntities`: the
    /// compare-exchange commands of `save_changes`, added to the session commands.
    pub(crate) fn prepare_compare_exchange_entities(
        &mut self,
        result: &mut SaveChangesData,
    ) -> Result<()> {
        if self.cluster_session.values.is_empty() {
            return Ok(());
        }
        if self.transaction_mode != TransactionMode::ClusterWide {
            return Err(Error::invalid_operation(
                "Performing cluster transaction operations require the 'TransactionMode' to be set to 'ClusterWide'.",
            ));
        }
        for command in self.cluster_session.commands()? {
            result.session_commands.push(command);
            result.slots.push(CommandSlot::Other);
        }
        Ok(())
    }

    /// Port of `TryGetMissingAtomicGuardFor`: the change vector a new document stored in a
    /// cluster-wide session must have, when a load found its atomic guard but not the document.
    pub(crate) fn missing_atomic_guard_change_vector(&self, id: &str) -> Option<String> {
        self.cluster_session
            .missing_atomic_guards
            .get(&id_key(id))
            .cloned()
    }

    /// Port of `ClearClusterSession` (`ClusterTransactionOperationsBase.Clear`).
    pub(crate) fn clear_cluster_session(&mut self) {
        self.cluster_session = ClusterTransactionState::default();
    }
}

/// Port of `IClusterTransactionOperations`/`IClusterTransactionOperationsAsync`: the
/// compare-exchange values of a cluster-wide session. Get it from
/// [`AdvancedSessionOperations::cluster_transaction`].
///
/// Values read here are tracked like documents: reading a key again returns the same
/// [`CompareExchangeSessionValue`] without a request, and `save_changes` stores the values
/// that changed (and creates and deletes the ones asked for) in the same cluster-wide
/// transaction as the documents, checking each value's index.
///
/// ```no_run
/// # use ravendb_client::documents::session::{SessionOptions, TransactionMode};
/// # use serde::{Deserialize, Serialize};
/// # #[derive(Serialize, Deserialize, ravendb_client::Document)]
/// # struct User { #[serde(default)] id: Option<String>, name: String }
/// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// let options = SessionOptions::new().transaction_mode(TransactionMode::ClusterWide);
/// let mut session = store.open_session_with(options)?;
/// session.store_with_id(User { id: None, name: "John".into() }, "users/1")?;
/// // Reserve the email: the transaction fails if someone else has it.
/// session
///     .advanced()
///     .cluster_transaction()
///     .create_compare_exchange_value("emails/john@example.com", "users/1".to_owned())?;
/// session.save_changes().await?;
/// # Ok(()) }
/// ```
pub struct ClusterTransactionOperations<'s> {
    session: &'s mut AdvancedSessionOperations,
}

impl fmt::Debug for ClusterTransactionOperations<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ClusterTransactionOperations")
            .field(
                "number_of_tracked_compare_exchange_values",
                &self.number_of_tracked_compare_exchange_values(),
            )
            .finish_non_exhaustive()
    }
}

impl ClusterTransactionOperations<'_> {
    /// Port of `CreateCompareExchangeValue<T>(key, value)`: `save_changes` creates the value
    /// (with index `0`, so the transaction fails if the key exists).
    ///
    /// Fails if the session already tracks a value for `key`, or created or deleted it.
    pub fn create_compare_exchange_value<T>(
        &mut self,
        key: impl Into<String>,
        value: T,
    ) -> Result<CompareExchangeSessionValue<T>>
    where
        T: Serialize + DeserializeOwned + Send + Sync + 'static,
    {
        self.session.assert_cluster_wide()?;
        let key = key.into();
        self.session
            .cluster_session
            .tracked_or_new(&key)?
            .create(value)
    }

    /// Port of `DeleteCompareExchangeValue(key, index)`: `save_changes` deletes the value if
    /// its index is still `index`.
    pub fn delete_compare_exchange_value(
        &mut self,
        key: impl Into<String>,
        index: i64,
    ) -> Result<()> {
        self.session.assert_cluster_wide()?;
        let key = key.into();
        self.session
            .cluster_session
            .tracked_or_new(&key)?
            .delete(index)
    }

    /// Port of `DeleteCompareExchangeValue<T>(item)`: `save_changes` deletes the value if its
    /// index is still the one `value` has.
    pub fn delete_tracked_compare_exchange_value<T>(
        &mut self,
        value: &CompareExchangeSessionValue<T>,
    ) -> Result<()> {
        self.delete_compare_exchange_value(value.key(), value.index())
    }

    /// Port of `GetCompareExchangeValue<T>(key)`: the value of `key` (`None` if there is
    /// none). A value the session tracks (or that a load included) is returned without a
    /// request.
    pub async fn get_compare_exchange_value<T>(
        &mut self,
        key: impl Into<String>,
    ) -> Result<Option<CompareExchangeSessionValue<T>>>
    where
        T: Serialize + DeserializeOwned + Send + Sync + 'static,
    {
        let key = key.into();
        let session = &mut *self.session;
        session.assert_cluster_wide()?;
        if let Some(value) = session.cluster_session.value_from_session::<T>(&key)? {
            return Ok(value);
        }
        let mut command = GetCompareExchangeValueCommand::<Value>::new(key.clone())?;
        session.increment_request_count()?;
        let executor = Arc::clone(&session.request_executor);
        executor
            .execute(&mut command, Some(&session.session_info))
            .await?;
        let no_tracking = session.no_tracking;
        match command.into_result() {
            Some(value) => session
                .cluster_session
                .register_value(value, no_tracking)?
                .get_value(),
            None => {
                session.cluster_session.register_missing(&key, no_tracking);
                Ok(None)
            }
        }
    }

    /// Port of `GetCompareExchangeValues<T>(keys)`: each key with its value (`None` for keys
    /// without one). Only keys the session doesn't track are requested, in one request.
    pub fn get_compare_exchange_values<T, I, S>(
        &mut self,
        keys: I,
    ) -> impl Future<Output = Result<ValueMap<T>>> + Send + '_
    where
        T: Serialize + DeserializeOwned + Send + Sync + 'static,
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let keys: Vec<String> = keys.into_iter().map(Into::into).collect();
        let session = &mut *self.session;
        async move {
            session.assert_cluster_wide()?;
            let (mut results, not_tracked) =
                session.cluster_session.values_from_session::<T>(&keys)?;
            if not_tracked.is_empty() {
                return Ok(results);
            }
            let mut command = GetCompareExchangeValuesCommand::<Value>::new(not_tracked.clone())?;
            session.increment_request_count()?;
            let executor = Arc::clone(&session.request_executor);
            executor
                .execute(&mut command, Some(&session.session_info))
                .await?;
            let mut by_key: HashMap<String, CompareExchangeValue<Value>> = command
                .into_result()
                .into_values()
                .map(|value| (id_key(&value.key), value))
                .collect();
            let no_tracking = session.no_tracking;
            for key in not_tracked {
                let value = match by_key.remove(&id_key(&key)) {
                    Some(value) => session
                        .cluster_session
                        .register_value(value, no_tracking)?
                        .get_value()?,
                    None => {
                        session.cluster_session.register_missing(&key, no_tracking);
                        None
                    }
                };
                results.insert(key, value);
            }
            Ok(results)
        }
    }

    /// Port of `GetCompareExchangeValues<T>(startsWith, start, pageSize)`: the values whose
    /// keys start with `prefix` (a page of 25 from the first, unless set on the builder).
    /// Always sends a request; the values read are tracked.
    pub fn get_compare_exchange_values_starting_with<T>(
        &mut self,
        prefix: impl Into<String>,
    ) -> CompareExchangeValuesStartingWith<'_, T>
    where
        T: Serialize + DeserializeOwned + Send + Sync + 'static,
    {
        CompareExchangeValuesStartingWith {
            session: &mut *self.session,
            prefix: prefix.into(),
            start: 0,
            page_size: 25,
            _value: PhantomData,
        }
    }

    /// Port of `Lazily`: compare-exchange reads deferred to the session's next multi-get.
    pub fn lazily(&mut self) -> LazyClusterTransactionOperations<'_> {
        LazyClusterTransactionOperations {
            session: &mut *self.session,
        }
    }

    /// Port of `IsTracked` (internal in C#, public in the Node.js client): whether the session
    /// tracks a value (or knows there is none) for `key`, so reading it needs no request.
    pub fn is_tracked(&mut self, key: &str) -> Result<bool> {
        self.session.cluster_session.is_tracked(key)
    }

    /// Port of `NumberOfTrackedCompareExchangeValues` (internal in C#, public in the Node.js
    /// client).
    pub fn number_of_tracked_compare_exchange_values(&self) -> usize {
        self.session.cluster_session.values.len()
    }
}

/// A read of the compare-exchange values whose keys start with a prefix:
/// [`ClusterTransactionOperations::get_compare_exchange_values_starting_with`]. Await it for
/// each key with its value.
#[must_use = "a read does nothing until it is awaited"]
pub struct CompareExchangeValuesStartingWith<'s, T> {
    session: &'s mut AdvancedSessionOperations,
    prefix: String,
    start: i32,
    page_size: i32,
    _value: PhantomData<fn() -> T>,
}

impl<T> fmt::Debug for CompareExchangeValuesStartingWith<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CompareExchangeValuesStartingWith")
            .field("prefix", &self.prefix)
            .field("start", &self.start)
            .field("page_size", &self.page_size)
            .finish_non_exhaustive()
    }
}

impl<T> CompareExchangeValuesStartingWith<'_, T> {
    /// Port of `start` (default `0`): how many matching values to skip.
    pub fn start(mut self, start: i32) -> Self {
        self.start = start;
        self
    }

    /// Port of `pageSize` (default `25`): how many values to read at most.
    pub fn page_size(mut self, page_size: i32) -> Self {
        self.page_size = page_size;
        self
    }
}

impl<'s, T> IntoFuture for CompareExchangeValuesStartingWith<'s, T>
where
    T: Serialize + DeserializeOwned + Send + Sync + 'static,
{
    type Output = Result<ValueMap<T>>;
    type IntoFuture = BoxFuture<'s, Self::Output>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let CompareExchangeValuesStartingWith {
                session,
                prefix,
                start,
                page_size,
                ..
            } = self;
            session.assert_cluster_wide()?;
            session.increment_request_count()?;
            let mut command = GetCompareExchangeValuesCommand::<Value>::starts_with(
                prefix,
                Some(start),
                Some(page_size),
            );
            let executor = Arc::clone(&session.request_executor);
            executor
                .execute(&mut command, Some(&session.session_info))
                .await?;
            let no_tracking = session.no_tracking;
            let mut results = HashMap::new();
            for (key, value) in command.into_result() {
                let value = session
                    .cluster_session
                    .register_value(value, no_tracking)?
                    .get_value()?;
                results.insert(key, value);
            }
            Ok(results)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn include(key: &str, index: i64, value: Value, change_vector: Option<&str>) -> Value {
        json!({"Key": key, "Index": index, "Value": value, "ChangeVector": change_vector})
    }

    #[test]
    fn atomic_guard_keys_are_recognized_case_insensitively() {
        assert!(is_atomic_guard_key("rvn-atomic/users/1"));
        assert!(is_atomic_guard_key("RVN-ATOMIC/users/1"));
        assert!(!is_atomic_guard_key("rvn-atomic"));
        assert!(!is_atomic_guard_key("users/1"));
        assert!(!is_atomic_guard_key("żółć-atomic/x"));
        let error = assert_not_atomic_guard("rvn-atomic/users/1").unwrap_err();
        assert_eq!(
            error.to_string(),
            "'rvn-atomic/users/1' is an atomic guard and you cannot load it via the session"
        );
    }

    #[test]
    fn includes_are_tracked_on_first_use() {
        let mut state = ClusterTransactionState::default();
        let includes = json!({
            "companies/cf": include("companies/cf", 5, json!({"Object": {"City": "Torun"}}), None),
            "companies/hx": include("companies/hx", -1, Value::Null, None),
        });
        state.register_includes(&includes, false).unwrap();
        assert_eq!(state.values.len(), 0);

        let value = state
            .value_from_session::<Value>("Companies/CF")
            .unwrap()
            .expect("included")
            .expect("exists");
        assert_eq!(value.get(), Some(json!({"City": "Torun"})));
        assert_eq!(value.index(), 5);
        assert_eq!(state.values.len(), 1);

        let missing = state.value_from_session::<Value>("companies/hx").unwrap();
        assert!(
            matches!(missing, Some(None)),
            "a missing include is known to be missing"
        );
        assert!(
            state
                .value_from_session::<Value>("companies/other")
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn atomic_guards_of_missing_documents_are_remembered() {
        let mut state = ClusterTransactionState::default();
        let includes = json!({
            "rvn-atomic/users/1": include("rvn-atomic/users/1", 3, json!({"Object": null}), Some("RAFT:3-abc")),
        });
        state.register_includes(&includes, true).unwrap();
        assert_eq!(
            state
                .missing_atomic_guards
                .get("users/1")
                .map(String::as_str),
            Some("RAFT:3-abc")
        );
        // Without the flag (queries), an atomic guard can't be included.
        let error = state.register_includes(&includes, false).unwrap_err();
        assert!(error.to_string().contains("is an atomic guard"), "{error}");
    }

    #[test]
    fn registering_values_reuses_tracked_ones() {
        let mut state = ClusterTransactionState::default();
        let first = state
            .register_value(CompareExchangeValue::new("k", 2, json!(1)), false)
            .unwrap()
            .get_value::<i32>()
            .unwrap()
            .unwrap();
        let second = state
            .register_value(CompareExchangeValue::new("K", 3, json!(2)), false)
            .unwrap()
            .get_value::<i32>()
            .unwrap()
            .unwrap();
        assert!(first.ptr_eq(&second));
        assert_eq!(first.get(), Some(2));
        assert_eq!(first.index(), 3);

        let untracked = state
            .register_value(CompareExchangeValue::new("k", 3, json!(2)), true)
            .unwrap()
            .get_value::<i32>()
            .unwrap()
            .unwrap();
        assert!(
            !untracked.ptr_eq(&first),
            "no-tracking sessions get a new value each time"
        );

        let error = state
            .register_value(
                CompareExchangeValue::new("rvn-atomic/x", 3, json!(2)),
                false,
            )
            .err()
            .expect("an atomic guard");
        assert!(error.to_string().contains("is an atomic guard"));
    }

    #[test]
    fn missing_values_are_tracked_unless_no_tracking() {
        let mut state = ClusterTransactionState::default();
        state.register_missing("a", true);
        assert!(!state.is_tracked("a").unwrap());
        state.register_missing("a", false);
        assert!(state.is_tracked("A").unwrap());
        assert!(matches!(
            state.value_from_session::<i32>("a").unwrap(),
            Some(None)
        ));
    }

    #[test]
    fn values_from_session_lists_untracked_keys_once() {
        let mut state = ClusterTransactionState::default();
        state.register_missing("a", false);
        let keys = vec!["a".to_owned(), "b".to_owned(), "B".to_owned()];
        let (values, not_tracked) = state.values_from_session::<i32>(&keys).unwrap();
        assert_eq!(values.len(), 1);
        assert!(values["a"].is_none());
        assert_eq!(not_tracked, vec!["b".to_owned()]);
    }

    #[test]
    fn commands_follow_the_tracking_order_and_update_state_applies_results() {
        let mut state = ClusterTransactionState::default();
        state.tracked_or_new("b").unwrap().create(1).unwrap();
        state.tracked_or_new("a").unwrap().create(2).unwrap();
        state.tracked_or_new("c").unwrap().delete(4).unwrap();
        let commands = state.commands().unwrap();
        let ids: Vec<_> = commands
            .iter()
            .map(|c| c.id().unwrap().to_owned())
            .collect();
        assert_eq!(ids, ["b", "a", "c"]);

        state.update_state("B", 10).unwrap();
        state.update_state("a", 11).unwrap();
        state.update_state("c", 12).unwrap();
        state.update_state("unknown", 13).unwrap();
        assert!(state.commands().unwrap().is_empty());
        let b = state
            .value_from_session::<i32>("b")
            .unwrap()
            .unwrap()
            .unwrap();
        assert_eq!(b.index(), 10);
    }
}
