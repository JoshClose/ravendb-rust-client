//! Port of `ClusterTransactionOperationsBase.CompareExchangeSessionValue` (in
//! `ClusterTransactionSession.cs`): one compare-exchange value a cluster-wide session tracks,
//! and [`CompareExchangeSessionValue`], the handle the session gives out for it.
//!
//! The C# session hands out a `CompareExchangeValue<T>` object and compares it with the stored
//! JSON at `SaveChanges`. Here the handle shares an `Arc` cell with the session, like
//! [`Doc`](crate::documents::session::Doc) (ADR-0001): user code borrows the value through
//! blocking `RwLock` guards, and the session only try-locks it, so a guard still held turns
//! into [`Error::EntityLocked`] instead of a deadlock.

use crate::constants::compare_exchange::OBJECT_FIELD_NAME;
use crate::constants::documents::metadata::KEY as METADATA_KEY;
use crate::documents::commands::batches::{
    CommandData, DeleteCompareExchangeCommandData, PutCompareExchangeCommandData,
};
use crate::documents::operations::compare_exchange::{
    CompareExchangeValue, validate_metadata_for_put,
};
use crate::documents::session::blittable_operation::values_equal;
use crate::documents::session::{DocMut, DocRef};
use crate::exceptions::{Error, Result};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};
use std::any::Any;
use std::fmt;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard, TryLockError};

/// The cell a [`CompareExchangeSessionValue`] points to.
pub(crate) struct ValueCell<T> {
    key: String,
    /// Set by the session when the value is saved or read again.
    index: AtomicI64,
    value: RwLock<Option<T>>,
    metadata: RwLock<Map<String, Value>>,
}

/// A compare-exchange value tracked by a cluster-wide session: what
/// [`ClusterTransactionOperations`](super::ClusterTransactionOperations) returns, the Rust form
/// of the `CompareExchangeValue<T>` the C# session hands out.
///
/// Reading the same key twice in a session returns the same handle, and clones share the
/// value, so a change made through one is seen through all of them. `save_changes` compares
/// the value and its metadata with what the session read, and stores them (with the index the
/// session read, so a concurrent change fails the transaction) when they differ:
///
/// ```no_run
/// # use ravendb_client::documents::session::{SessionOptions, TransactionMode};
/// # use serde::{Deserialize, Serialize};
/// # #[derive(Clone, Serialize, Deserialize)]
/// # struct Address { city: String }
/// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// let options = SessionOptions::new().transaction_mode(TransactionMode::ClusterWide);
/// let mut session = store.open_session_with(options)?;
/// let address = session
///     .advanced()
///     .cluster_transaction()
///     .get_compare_exchange_value::<Address>("companies/cf")
///     .await?
///     .expect("exists");
/// address.modify(|a| {
///     if let Some(a) = a {
///         a.city = "Torun".to_owned();
///     }
/// });
/// session.save_changes().await?; // stored only if no one changed it meanwhile
/// # Ok(()) }
/// ```
///
/// The value is an `Option` because a compare-exchange entry can hold `null`. Borrow it with
/// [`modify`](Self::modify) and [`with`](Self::with), or with the [`read`](Self::read) and
/// [`write`](Self::write) guards; don't hold a guard across an `.await`. The session reports
/// [`Error::EntityLocked`] when it needs a value a guard still holds.
pub struct CompareExchangeSessionValue<T> {
    cell: Arc<ValueCell<T>>,
}

impl<T> Clone for CompareExchangeSessionValue<T> {
    fn clone(&self) -> Self {
        Self {
            cell: Arc::clone(&self.cell),
        }
    }
}

impl<T: fmt::Debug> fmt::Debug for CompareExchangeSessionValue<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut debug = f.debug_struct("CompareExchangeSessionValue");
        debug
            .field("key", &self.cell.key)
            .field("index", &self.index());
        match self.cell.value.try_read() {
            Ok(value) => debug.field("value", &*value).finish(),
            Err(TryLockError::Poisoned(value)) => {
                debug.field("value", &*value.into_inner()).finish()
            }
            Err(TryLockError::WouldBlock) => debug.finish_non_exhaustive(),
        }
    }
}

impl<T> CompareExchangeSessionValue<T> {
    fn new(key: String, index: i64, value: Option<T>, metadata: Map<String, Value>) -> Self {
        Self {
            cell: Arc::new(ValueCell {
                key,
                index: AtomicI64::new(index),
                value: RwLock::new(value),
                metadata: RwLock::new(metadata),
            }),
        }
    }

    /// Port of `Key`.
    pub fn key(&self) -> &str {
        &self.cell.key
    }

    /// Port of `Index`: the index the session last read or saved; `0` for a value created in
    /// this session and not saved yet.
    pub fn index(&self) -> i64 {
        self.cell.index.load(Ordering::Acquire)
    }

    /// Borrows the value. Blocks while another thread holds a [`write`](Self::write) guard;
    /// deadlocks if this thread holds one.
    pub fn read(&self) -> DocRef<'_, Option<T>> {
        self.cell
            .value
            .read()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Borrows the value mutably. Blocks while another guard exists; deadlocks if this thread
    /// holds one.
    pub fn write(&self) -> DocMut<'_, Option<T>> {
        self.cell
            .value
            .write()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Runs `f` with the value borrowed mutably.
    pub fn modify<R>(&self, f: impl FnOnce(&mut Option<T>) -> R) -> R {
        f(&mut self.write())
    }

    /// Runs `f` with the value borrowed.
    pub fn with<R>(&self, f: impl FnOnce(&Option<T>) -> R) -> R {
        f(&self.read())
    }

    /// A copy of the value.
    pub fn get(&self) -> Option<T>
    where
        T: Clone,
    {
        self.read().clone()
    }

    /// Replaces the value (C#'s `Value = …`).
    pub fn set(&self, value: Option<T>) {
        *self.write() = value;
    }

    /// Port of `Metadata`: a copy of the metadata (`@metadata` of the stored value, such as
    /// `@expires`).
    pub fn metadata(&self) -> Map<String, Value> {
        self.cell
            .metadata
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Runs `f` with the metadata borrowed mutably. `save_changes` stores the metadata as it is
    /// then: keys added, changed or removed here are added, changed or removed on the server.
    pub fn modify_metadata<R>(&self, f: impl FnOnce(&mut Map<String, Value>) -> R) -> R {
        f(&mut self
            .cell
            .metadata
            .write()
            .unwrap_or_else(PoisonError::into_inner))
    }

    /// Whether both handles point to the same tracked value (C#'s `ReferenceEquals`).
    pub fn ptr_eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.cell, &other.cell)
    }
}

/// The JSON form of a value, as stored (C#'s `_originalValue`) or about to be stored.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Snapshot {
    /// The `Object` of the stored entry; `Null` for no value.
    object: Value,
    metadata: Map<String, Value>,
    index: i64,
}

impl Snapshot {
    fn from_server(value: &CompareExchangeValue<Value>) -> Self {
        Self {
            object: value.value.clone().unwrap_or(Value::Null),
            metadata: value.metadata.clone().unwrap_or_default(),
            index: value.index,
        }
    }

    /// Port of `HasChanged`, plus the metadata comparison of `GetCommand`.
    fn differs_from(&self, other: &Snapshot) -> bool {
        self.index != other.index
            || !json_equal(&self.object, &other.object)
            || !maps_equal(&self.metadata, &other.metadata)
    }

    /// The stored form: `{"Object": value, "@metadata": {…}}` (C#'s `ConvertEntity`).
    fn document(&self) -> Value {
        let mut document = Map::new();
        document.insert(OBJECT_FIELD_NAME.to_owned(), self.object.clone());
        if !self.metadata.is_empty() {
            document.insert(
                METADATA_KEY.to_owned(),
                Value::Object(self.metadata.clone()),
            );
        }
        Value::Object(document)
    }
}

/// Deep JSON equality with numbers compared as C# compares blittable numbers (`1` equals
/// `1.0`).
fn json_equal(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Object(a), Value::Object(b)) => maps_equal(a, b),
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| json_equal(a, b))
        }
        _ => values_equal(a, b),
    }
}

fn maps_equal(a: &Map<String, Value>, b: &Map<String, Value>) -> bool {
    a.len() == b.len()
        && a.iter()
            .all(|(key, value)| b.get(key).is_some_and(|other| json_equal(value, other)))
}

/// What the session needs from a handle without knowing its type.
trait TrackedValue: Send + Sync {
    /// The value and metadata as JSON, with `index`. Try-locks: a guard the user holds gives
    /// [`Error::EntityLocked`].
    fn snapshot(&self, index: i64) -> Result<Snapshot>;
    /// Port of `_value.Index = …`.
    fn set_index(&self, index: i64);
    /// Port of `PopulateEntity`: replaces the value and metadata with the stored ones.
    fn refresh(&self, value: &CompareExchangeValue<Value>) -> Result<()>;
}

impl<T> TrackedValue for ValueCell<T>
where
    T: Serialize + DeserializeOwned + Send + Sync + 'static,
{
    fn snapshot(&self, index: i64) -> Result<Snapshot> {
        let object = {
            let value = try_read(&self.value, &self.key)?;
            match &*value {
                Some(value) => serde_json::to_value(value)
                    .map_err(|e| Error::serialization("the compare exchange value", e))?,
                None => Value::Null,
            }
        };
        let metadata = try_read(&self.metadata, &self.key)?.clone();
        Ok(Snapshot {
            object,
            metadata,
            index,
        })
    }

    fn set_index(&self, index: i64) {
        self.index.store(index, Ordering::Release);
    }

    fn refresh(&self, value: &CompareExchangeValue<Value>) -> Result<()> {
        let entity = deserialize::<T>(value.value.as_ref())?;
        *try_write(&self.value, &self.key)? = entity;
        *try_write(&self.metadata, &self.key)? = value.metadata.clone().unwrap_or_default();
        Ok(())
    }
}

fn deserialize<T: DeserializeOwned>(value: Option<&Value>) -> Result<Option<T>> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(value) => serde_json::from_value(value.clone())
            .map(Some)
            .map_err(|e| Error::deserialization("the compare exchange value", e)),
    }
}

fn try_read<'a, V>(lock: &'a RwLock<V>, key: &str) -> Result<RwLockReadGuard<'a, V>> {
    match lock.try_read() {
        Ok(guard) => Ok(guard),
        Err(TryLockError::Poisoned(poisoned)) => Ok(poisoned.into_inner()),
        Err(TryLockError::WouldBlock) => Err(value_locked(key)),
    }
}

fn try_write<'a, V>(lock: &'a RwLock<V>, key: &str) -> Result<RwLockWriteGuard<'a, V>> {
    match lock.try_write() {
        Ok(guard) => Ok(guard),
        Err(TryLockError::Poisoned(poisoned)) => Ok(poisoned.into_inner()),
        Err(TryLockError::WouldBlock) => Err(value_locked(key)),
    }
}

fn value_locked(key: &str) -> Error {
    Error::EntityLocked {
        message: format!(
            "Cannot save the compare exchange value '{key}': a read() or write() guard still borrows it. Drop the guard before calling the session; don't hold one across an .await."
        ),
        id: key.to_owned(),
    }
}

/// The handle of a session value, typed and type-erased.
struct Handle {
    tracked: Arc<dyn TrackedValue>,
    any: Arc<dyn Any + Send + Sync>,
    type_name: &'static str,
}

impl Handle {
    fn new<T>(handle: &CompareExchangeSessionValue<T>) -> Self
    where
        T: Serialize + DeserializeOwned + Send + Sync + 'static,
    {
        Self {
            tracked: handle.cell.clone(),
            any: handle.cell.clone(),
            type_name: std::any::type_name::<T>(),
        }
    }
}

impl fmt::Debug for Handle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Handle")
            .field("type_name", &self.type_name)
            .finish_non_exhaustive()
    }
}

/// Port of `CompareExchangeSessionValue.CompareExchangeValueState`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CompareExchangeValueState {
    /// Read from the server (or saved by this session).
    None,
    /// Created in this session and not saved yet.
    Created,
    /// Deleted in this session and not saved yet.
    Deleted,
    /// Known not to exist.
    Missing,
}

/// Port of `ClusterTransactionOperationsBase.CompareExchangeSessionValue`.
#[derive(Debug)]
pub(crate) struct SessionValue {
    key: String,
    index: i64,
    /// C#'s `_originalValue`: what the server has, as far as the session knows.
    original: Option<Snapshot>,
    /// C#'s `_value`: the handle given out, once one is.
    handle: Option<Handle>,
    state: CompareExchangeValueState,
    /// What the last `command` sent; it becomes `original` when the save succeeds. (C#
    /// replaces `_originalValue` while preparing the save, so a failed save isn't retried.)
    pending: Option<Snapshot>,
}

impl SessionValue {
    pub(crate) fn new(
        key: impl Into<String>,
        index: i64,
        state: CompareExchangeValueState,
    ) -> Self {
        Self {
            key: key.into(),
            index,
            original: None,
            handle: None,
            state,
            pending: None,
        }
    }

    /// Port of `CompareExchangeSessionValue(CompareExchangeValue<BlittableJsonReaderObject>)`.
    pub(crate) fn from_server(value: &CompareExchangeValue<Value>) -> Self {
        let state = if value.index >= 0 {
            CompareExchangeValueState::None
        } else {
            CompareExchangeValueState::Missing
        };
        let mut session_value = Self::new(value.key.clone(), value.index, state);
        if value.index > 0 {
            session_value.original = Some(Snapshot::from_server(value));
        }
        session_value
    }

    #[cfg(test)]
    pub(crate) fn state(&self) -> CompareExchangeValueState {
        self.state
    }

    /// Port of `GetValue<T>`: the handle, created on first use from what the server has.
    pub(crate) fn get_value<T>(&mut self) -> Result<Option<CompareExchangeSessionValue<T>>>
    where
        T: Serialize + DeserializeOwned + Send + Sync + 'static,
    {
        match self.state {
            CompareExchangeValueState::None | CompareExchangeValueState::Created => {
                if let Some(handle) = &self.handle {
                    return match handle.any.clone().downcast::<ValueCell<T>>() {
                        Ok(cell) => Ok(Some(CompareExchangeSessionValue { cell })),
                        Err(_) => Err(self.type_mismatch::<T>(handle.type_name)),
                    };
                }
                let (entity, metadata) = match &self.original {
                    Some(original) => (
                        deserialize::<T>(Some(&original.object))?,
                        original.metadata.clone(),
                    ),
                    None => (None, Map::new()),
                };
                let value = CompareExchangeSessionValue::new(
                    self.key.clone(),
                    self.index,
                    entity,
                    metadata,
                );
                self.handle = Some(Handle::new(&value));
                Ok(Some(value))
            }
            CompareExchangeValueState::Missing | CompareExchangeValueState::Deleted => Ok(None),
        }
    }

    fn type_mismatch<T>(&self, actual: &str) -> Error {
        let expected = std::any::type_name::<T>();
        Error::TypeMismatch {
            message: format!(
                "Compare exchange value '{}' is tracked by this session as {actual} and can't be read as {expected}. Use one type per key in a session.",
                self.key
            ),
            id: self.key.clone(),
            expected: expected.to_owned(),
            actual: actual.to_owned(),
        }
    }

    /// Port of `Create<T>`.
    pub(crate) fn create<T>(&mut self, item: T) -> Result<CompareExchangeSessionValue<T>>
    where
        T: Serialize + DeserializeOwned + Send + Sync + 'static,
    {
        self.assert_state()?;
        if self.handle.is_some() {
            return Err(Error::invalid_operation(format!(
                "The compare exchange value with key '{}' is already tracked.",
                self.key
            )));
        }
        self.index = 0;
        let value = CompareExchangeSessionValue::new(self.key.clone(), 0, Some(item), Map::new());
        self.handle = Some(Handle::new(&value));
        self.state = CompareExchangeValueState::Created;
        Ok(value)
    }

    /// Port of `Delete`.
    pub(crate) fn delete(&mut self, index: i64) -> Result<()> {
        self.assert_state()?;
        self.index = index;
        self.state = CompareExchangeValueState::Deleted;
        Ok(())
    }

    /// Port of `AssertState`.
    fn assert_state(&self) -> Result<()> {
        match self.state {
            CompareExchangeValueState::None | CompareExchangeValueState::Missing => Ok(()),
            CompareExchangeValueState::Created => Err(Error::invalid_operation(format!(
                "The compare exchange value with key '{}' was already stored.",
                self.key
            ))),
            CompareExchangeValueState::Deleted => Err(Error::invalid_operation(format!(
                "The compare exchange value with key '{}' was already deleted.",
                self.key
            ))),
        }
    }

    /// Port of `GetCommand`: the command `save_changes` sends for this value, if any.
    pub(crate) fn command(&mut self) -> Result<Option<Box<dyn CommandData>>> {
        match self.state {
            CompareExchangeValueState::None | CompareExchangeValueState::Created => {
                let Some(handle) = &self.handle else {
                    return Ok(None);
                };
                let snapshot = handle.tracked.snapshot(self.index)?;
                if !snapshot.metadata.is_empty() {
                    validate_metadata_for_put(&self.key, &snapshot.metadata)?;
                }
                let changed = self
                    .original
                    .as_ref()
                    .is_none_or(|original| original.differs_from(&snapshot));
                if !changed {
                    self.pending = None;
                    return Ok(None);
                }
                let command = PutCompareExchangeCommandData::new(
                    &self.key,
                    &snapshot.document(),
                    self.index,
                )?;
                self.pending = Some(snapshot);
                Ok(Some(Box::new(command)))
            }
            CompareExchangeValueState::Deleted => Ok(Some(Box::new(
                DeleteCompareExchangeCommandData::new(&self.key, self.index),
            ))),
            CompareExchangeValueState::Missing => Ok(None),
        }
    }

    /// Port of `UpdateState`: the save stored (or deleted) the value at `index`.
    pub(crate) fn update_state(&mut self, index: i64) {
        self.index = index;
        self.state = CompareExchangeValueState::None;
        if let Some(pending) = self.pending.take() {
            self.original = Some(pending);
        }
        if let Some(original) = &mut self.original {
            original.index = index;
        }
        if let Some(handle) = &self.handle {
            handle.tracked.set_index(index);
        }
    }

    /// Port of `UpdateValue`: the server sent the value again.
    pub(crate) fn update_value(&mut self, value: &CompareExchangeValue<Value>) -> Result<()> {
        self.index = value.index;
        self.state = if value.index >= 0 {
            CompareExchangeValueState::None
        } else {
            CompareExchangeValueState::Missing
        };
        self.original = Some(Snapshot::from_server(value));
        self.pending = None;
        if let Some(handle) = &self.handle {
            handle.tracked.set_index(value.index);
            handle.tracked.refresh(value)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::documents::commands::batches::CommandType;
    use crate::documents::conventions::DocumentConventions;
    use serde::Deserialize;
    use serde_json::json;

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct Address {
        city: String,
    }

    fn address(city: &str) -> Address {
        Address { city: city.into() }
    }

    fn server_value(
        key: &str,
        index: i64,
        object: Value,
        metadata: Option<Value>,
    ) -> CompareExchangeValue<Value> {
        let mut value = CompareExchangeValue::new(key, index, object);
        if let Some(Value::Object(metadata)) = metadata {
            value = value.with_metadata(metadata);
        }
        value
    }

    fn command_json(command: &dyn CommandData) -> Value {
        let raw = command.to_json(&DocumentConventions::default()).unwrap();
        serde_json::from_str(raw.get()).unwrap()
    }

    fn assert_send_sync<T: Send + Sync>() {}

    #[test]
    fn handles_are_send_and_sync() {
        assert_send_sync::<CompareExchangeSessionValue<Address>>();
        assert_send_sync::<SessionValue>();
    }

    #[test]
    fn created_values_are_put_with_index_zero_once() {
        let mut value = SessionValue::new("emails/a", 0, CompareExchangeValueState::None);
        let handle = value.create(address("Torun")).unwrap();
        assert_eq!(handle.index(), 0);
        assert_eq!(value.state(), CompareExchangeValueState::Created);

        let command = value.command().unwrap().expect("a put");
        assert_eq!(command.command_type(), CommandType::CompareExchangePut);
        assert_eq!(
            command_json(command.as_ref()),
            json!({"Id": "emails/a", "Document": {"Object": {"City": "Torun"}}, "Index": 0, "Type": "CompareExchangePUT"})
        );

        value.update_state(7);
        assert_eq!(handle.index(), 7);
        assert_eq!(value.state(), CompareExchangeValueState::None);
        assert!(
            value.command().unwrap().is_none(),
            "unchanged after the save"
        );

        handle.modify(|a| a.as_mut().unwrap().city = "Hadera".into());
        let command = value.command().unwrap().expect("a put");
        assert_eq!(
            command_json(command.as_ref())["Index"],
            json!(7),
            "the put checks the saved index"
        );
    }

    #[test]
    fn create_and_delete_check_the_state() {
        let mut value = SessionValue::new("k", 0, CompareExchangeValueState::None);
        value.create(1).unwrap();
        let error = value.create(2).unwrap_err().to_string();
        assert!(error.contains("was already stored"), "{error}");
        let error = value.delete(1).unwrap_err().to_string();
        assert!(error.contains("was already stored"), "{error}");

        let mut value = SessionValue::new("k", 0, CompareExchangeValueState::None);
        value.delete(5).unwrap();
        let error = value.create(2).unwrap_err().to_string();
        assert!(error.contains("was already deleted"), "{error}");
        let command = value.command().unwrap().expect("a delete");
        assert_eq!(
            command_json(command.as_ref()),
            json!({"Id": "k", "Index": 5, "Type": "CompareExchangeDELETE"})
        );

        let mut loaded = SessionValue::from_server(&server_value("k", 3, json!(1), None));
        loaded.get_value::<i32>().unwrap();
        let error = loaded.create(2).unwrap_err().to_string();
        assert!(error.contains("is already tracked"), "{error}");

        let mut missing = SessionValue::new("k", -1, CompareExchangeValueState::Missing);
        assert!(missing.get_value::<i32>().unwrap().is_none());
        missing.create(2).unwrap();
    }

    #[test]
    fn loaded_values_are_put_only_when_changed() {
        let mut value =
            SessionValue::from_server(&server_value("k", 10, json!({"City": "Torun"}), None));
        let handle = value.get_value::<Address>().unwrap().unwrap();
        assert_eq!(handle.get(), Some(address("Torun")));
        assert_eq!(handle.index(), 10);
        assert!(value.command().unwrap().is_none());
        assert!(
            value
                .get_value::<Address>()
                .unwrap()
                .unwrap()
                .ptr_eq(&handle),
            "one handle per value"
        );

        handle.set(Some(address("Hadera")));
        let command = value.command().unwrap().expect("a put");
        assert_eq!(
            command_json(command.as_ref())["Document"],
            json!({"Object": {"City": "Hadera"}})
        );
        // Not saved: the next save sends it again.
        assert!(value.command().unwrap().is_some());
    }

    #[test]
    fn numbers_compare_by_value() {
        let mut value = SessionValue::from_server(&server_value("k", 1, json!({"V": 1}), None));
        #[derive(Serialize, Deserialize)]
        struct Float {
            #[serde(rename = "V")]
            v: f64,
        }
        value.get_value::<Float>().unwrap();
        assert!(value.command().unwrap().is_none(), "1 equals 1.0");
    }

    #[test]
    fn metadata_changes_are_saved() {
        let mut value = SessionValue::from_server(&server_value(
            "k",
            2,
            json!("v"),
            Some(json!({"@expires": "2030-01-01T00:00:00.0000000Z"})),
        ));
        let handle = value.get_value::<String>().unwrap().unwrap();
        assert_eq!(
            handle.metadata().get("@expires"),
            Some(&json!("2030-01-01T00:00:00.0000000Z"))
        );
        assert!(value.command().unwrap().is_none());

        handle.modify_metadata(|m| m.insert("Owner".into(), json!("me")));
        let command = value.command().unwrap().expect("a put");
        assert_eq!(
            command_json(command.as_ref())["Document"],
            json!({"Object": "v", "@metadata": {"@expires": "2030-01-01T00:00:00.0000000Z", "Owner": "me"}})
        );

        handle.modify_metadata(|m| m.insert("@expires".into(), json!(5)));
        let error = value.command().unwrap_err().to_string();
        assert!(error.contains("is not valid"), "{error}");
    }

    #[test]
    fn locked_values_fail_the_save_instead_of_waiting() {
        let mut value = SessionValue::from_server(&server_value("k", 2, json!(1), None));
        let handle = value.get_value::<i32>().unwrap().unwrap();
        let guard = handle.write();
        let error = value.command().unwrap_err();
        assert!(
            matches!(error, Error::EntityLocked { ref id, .. } if id == "k"),
            "{error}"
        );
        drop(guard);
        assert!(value.command().unwrap().is_none());
    }

    #[test]
    fn a_second_type_is_a_type_mismatch() {
        let mut value = SessionValue::from_server(&server_value("k", 2, json!(1), None));
        value.get_value::<i32>().unwrap();
        let error = value.get_value::<String>().unwrap_err();
        assert!(matches!(error, Error::TypeMismatch { .. }), "{error}");
    }

    #[test]
    fn reading_again_refreshes_the_handle() {
        let mut value =
            SessionValue::from_server(&server_value("k", 2, json!({"City": "A"}), None));
        let handle = value.get_value::<Address>().unwrap().unwrap();
        value
            .update_value(&server_value("k", 9, json!({"City": "B"}), None))
            .unwrap();
        assert_eq!(handle.get(), Some(address("B")));
        assert_eq!(handle.index(), 9);
        assert!(value.command().unwrap().is_none());

        value
            .update_value(&CompareExchangeValue {
                key: "k".into(),
                index: -1,
                value: None,
                change_vector: None,
                metadata: None,
            })
            .unwrap();
        assert_eq!(value.state(), CompareExchangeValueState::Missing);
        assert!(value.get_value::<Address>().unwrap().is_none());
    }

    #[test]
    fn deleted_and_saved_values_send_nothing_more() {
        let mut value = SessionValue::from_server(&server_value("k", 4, json!(1), None));
        value.get_value::<i32>().unwrap();
        value.delete(4).unwrap();
        assert!(value.get_value::<i32>().unwrap().is_none());
        assert!(value.command().unwrap().is_some());
        value.update_state(12);
        assert!(value.command().unwrap().is_none());
    }

    #[test]
    fn stored_nulls_read_as_none() {
        let mut value = SessionValue::from_server(&server_value("k", 4, Value::Null, None));
        let handle = value.get_value::<i32>().unwrap().unwrap();
        assert_eq!(handle.get(), None);
        assert!(value.command().unwrap().is_none());
        handle.set(Some(3));
        let command = value.command().unwrap().unwrap();
        assert_eq!(
            command_json(command.as_ref())["Document"],
            json!({"Object": 3})
        );
    }
}
