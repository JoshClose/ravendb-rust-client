//! Port of `Raven.Client/Documents/Subscriptions/SubscriptionBatchBase.cs` and
//! `SubscriptionBatch.cs` (with `BatchFromServer` from `SubscriptionWorkerOptions.cs`).

use super::messages::ServerMessage;
use crate::constants::documents::metadata;
use crate::documents::DocumentStore;
use crate::documents::conventions::DocumentConventions;
use crate::documents::session::{
    AdvancedSessionOperations, Doc, Document, DocumentSession, SessionOptions, TransactionMode,
};
use crate::exceptions::{Error, Result};
use crate::http::RequestExecutor;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Converts a document from the server into a batch item's value.
type ConvertFn<T> = fn(&Value, &str, &DocumentConventions) -> Result<T>;

/// Tracks a batch item in a session opened from the batch.
type RegisterFn<T> = fn(&mut AdvancedSessionOperations, &str, &Doc<T>, &Value) -> Result<()>;

/// How a worker turns documents into `T` and tracks them in sessions: documents for
/// [`Document`] types, nothing for revisions (C# never tracks revisions).
pub(crate) struct ItemOps<T> {
    convert: ConvertFn<T>,
    register: Option<RegisterFn<T>>,
    revisions: bool,
}

impl<T> Clone for ItemOps<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for ItemOps<T> {}

impl<T: Document> ItemOps<T> {
    /// Documents of type `T`, tracked by sessions opened from a batch.
    pub(crate) fn documents() -> Self {
        Self {
            convert: convert_document::<T>,
            register: Some(register_document::<T>),
            revisions: false,
        }
    }
}

impl<T: DeserializeOwned> ItemOps<T> {
    /// Revisions (`T` is a `Revision<_>`), never tracked.
    pub(crate) fn revisions() -> Self {
        Self {
            convert: convert_value::<T>,
            register: None,
            revisions: true,
        }
    }
}

fn convert_value<T: DeserializeOwned>(
    document: &Value,
    _id: &str,
    _conventions: &DocumentConventions,
) -> Result<T> {
    T::deserialize(document).map_err(|e| Error::deserialization("a subscription document", e))
}

/// C# converts the document and then sets the identity (`EnsureDocumentId`, through
/// `GenerateEntityIdOnTheClient.TrySetIdentity`), as the session does for loaded documents.
fn convert_document<T: Document>(
    document: &Value,
    id: &str,
    conventions: &DocumentConventions,
) -> Result<T> {
    let mut entity: T = convert_value(document, id, conventions)?;
    if !id.is_empty() && (!T::DESCRIPTOR.dynamic || conventions.add_id_field_to_dynamic_objects()) {
        entity.set_identity(id);
    }
    Ok(entity)
}

fn register_document<T: Document>(
    session: &mut AdvancedSessionOperations,
    id: &str,
    doc: &Doc<T>,
    document: &Value,
) -> Result<()> {
    session.register_external_loaded_into_the_session(id, doc, document)
}

/// Port of `BatchFromServer`: the messages of one batch.
#[derive(Debug, Default)]
pub(crate) struct BatchFromServer {
    pub(crate) messages: Vec<ServerMessage>,
    pub(crate) includes: Vec<Map<String, Value>>,
    pub(crate) counter_includes: Vec<CounterIncludes>,
    pub(crate) time_series_includes: Vec<Map<String, Value>>,
}

/// One counter include message of a batch (C#'s `BatchFromServer.CounterIncludes` entry).
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct CounterIncludes {
    /// The counters, by document id: arrays of counter details (`CounterName`,
    /// `TotalValue`, …), `null` for a missing counter.
    pub counters: Map<String, Value>,
    /// The counter names the subscription asked for, by document id.
    pub included_counter_names: HashMap<String, Vec<String>>,
}

/// Port of `SubscriptionBatch<T>`: the documents of one batch from the server, given to a
/// worker's batch processor.
///
/// Cloning is cheap: clones share the batch. A session opened from the batch with
/// [`open_session`](Self::open_session) tracks the batch's documents, so changing an item's
/// [`Doc`] and calling `save_changes` saves it.
pub struct SubscriptionBatch<T> {
    inner: Arc<BatchInner<T>>,
}

struct BatchInner<T> {
    items: Vec<SubscriptionBatchItem<T>>,
    last_sent_change_vector_in_batch: Option<String>,
    includes: Vec<Map<String, Value>>,
    counter_includes: Vec<CounterIncludes>,
    time_series_includes: Vec<Map<String, Value>>,
    store: DocumentStore,
    database: String,
    request_executor: Arc<RequestExecutor>,
    register: Option<RegisterFn<T>>,
    session_opened: AtomicBool,
}

impl<T> Clone for SubscriptionBatch<T> {
    fn clone(&self) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
        }
    }
}

impl<T: fmt::Debug> fmt::Debug for SubscriptionBatch<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SubscriptionBatch")
            .field("database", &self.inner.database)
            .field("items", &self.inner.items)
            .field(
                "last_sent_change_vector_in_batch",
                &self.inner.last_sent_change_vector_in_batch,
            )
            .finish_non_exhaustive()
    }
}

impl<T> SubscriptionBatch<T> {
    /// Port of `InitializeAsync`: builds the items from the server's messages.
    ///
    /// `previous_change_vector` is the last change vector of the connection's previous batch.
    /// C# reuses one batch object per connection and `InitializeAsync` only assigns
    /// `LastSentChangeVectorInBatch` per document, so a batch without documents keeps the
    /// previous batch's value, and that is what its acknowledgment carries.
    pub(crate) fn initialize(
        batch: BatchFromServer,
        ops: ItemOps<T>,
        store: DocumentStore,
        database: String,
        request_executor: Arc<RequestExecutor>,
        previous_change_vector: Option<String>,
    ) -> Result<Self> {
        let conventions = request_executor.conventions().clone();
        let mut items = Vec::with_capacity(batch.messages.len());
        let mut last_sent_change_vector_in_batch = previous_change_vector;
        for message in batch.messages {
            let document = message.data.unwrap_or(Value::Null);
            let (metadata, id, change_vector) = metadata_from_document(&document)?;
            last_sent_change_vector_in_batch = Some(change_vector.clone());
            let projection = metadata
                .get(metadata::PROJECTION)
                .and_then(Value::as_bool)
                .unwrap_or(false);
            tracing::debug!(%id, %change_vector, "got a subscription document");
            let result = match &message.exception {
                Some(_) => None,
                None => {
                    let value = (ops.convert)(&document, &id, &conventions).map_err(|_| {
                        Error::SubscriptionClosed {
                            message: format!(
                                "Could not serialize document '{id}' to '{}'. Closing the subscription.",
                                std::any::type_name::<T>()
                            ),
                            can_reconnect: false,
                            no_docs_left: false,
                        }
                    })?;
                    Some(Doc::new(value, Some(id.clone())))
                }
            };
            items.push(SubscriptionBatchItem {
                id,
                change_vector,
                projection,
                revision: ops.revisions,
                exception_message: message.exception,
                result,
                metadata,
                raw_result: document,
            });
        }
        Ok(Self {
            inner: Arc::new(BatchInner {
                items,
                last_sent_change_vector_in_batch,
                includes: batch.includes,
                counter_includes: batch.counter_includes,
                time_series_includes: batch.time_series_includes,
                store,
                database,
                request_executor,
                register: ops.register,
                session_opened: AtomicBool::new(false),
            }),
        })
    }

    /// Port of `Items`: the batch's documents.
    pub fn items(&self) -> &[SubscriptionBatchItem<T>] {
        &self.inner.items
    }

    /// Port of `NumberOfItemsInBatch`.
    pub fn number_of_items_in_batch(&self) -> usize {
        self.inner.items.len()
    }

    /// Port of `NumberOfIncludes` (internal in C#): how many include messages the batch
    /// came with.
    pub fn number_of_includes(&self) -> usize {
        self.inner.includes.len()
    }

    /// Port of `LastSentChangeVectorInBatch`: the change vector of the batch's last
    /// document, which the worker acknowledges. For a batch without documents it is the
    /// previous batch's (of the same connection), as in C#; `None` when there was none.
    pub fn last_sent_change_vector_in_batch(&self) -> Option<&str> {
        self.inner.last_sent_change_vector_in_batch.as_deref()
    }

    /// The included documents, by id, one map per include message (C# keeps them for the
    /// session only). A missing document is `null`.
    pub fn includes(&self) -> &[Map<String, Value>] {
        &self.inner.includes
    }

    /// The included counters, one entry per counter include message (C# keeps them for the
    /// session only).
    pub fn counter_includes(&self) -> &[CounterIncludes] {
        &self.inner.counter_includes
    }

    /// The included time series, one map per time-series include message (C# keeps them
    /// for the session only).
    pub fn time_series_includes(&self) -> &[Map<String, Value>] {
        &self.inner.time_series_includes
    }

    /// The database the batch comes from.
    pub fn database(&self) -> &str {
        &self.inner.database
    }

    /// Port of `OpenAsyncSession()`: a session on the node the worker is connected to,
    /// tracking the batch's documents and included documents. A batch can open one session.
    pub fn open_session(&self) -> Result<DocumentSession> {
        self.open_session_internal(SessionOptions::new())
    }

    /// Port of `OpenAsyncSession(SessionOptions)`: like [`open_session`](Self::open_session)
    /// with options. The database and request executor are the batch's, so they can't be
    /// set, and only single-node transactions are supported.
    pub fn open_session_with(&self, options: SessionOptions) -> Result<DocumentSession> {
        if options.database.is_some() {
            return Err(Error::invalid_operation(
                "Cannot set 'Database' when session is opened in subscription.",
            ));
        }
        if options.request_executor.is_some() {
            return Err(Error::invalid_operation(
                "Cannot set 'RequestExecutor' when session is opened in subscription.",
            ));
        }
        if options.transaction_mode != TransactionMode::SingleNode {
            return Err(Error::invalid_operation(
                "Cannot set 'TransactionMode' when session is opened in subscription. Only 'SingleNode' mode is supported.",
            ));
        }
        self.open_session_internal(options)
    }

    fn open_session_internal(&self, mut options: SessionOptions) -> Result<DocumentSession> {
        if self.inner.session_opened.swap(true, Ordering::AcqRel) {
            return Err(Error::invalid_operation(
                "Session can only be opened once per each Subscription batch",
            ));
        }
        options.database = Some(self.inner.database.clone());
        options.request_executor = Some(Arc::clone(&self.inner.request_executor));
        let mut session = self.inner.store.open_session_with(options)?;
        self.load_data_to_session(&mut session.advanced)?;
        Ok(session)
    }

    /// Port of `LoadDataToSession`: the session tracks the batch's documents and holds its
    /// included documents, counters and time series, so reading them makes no request.
    fn load_data_to_session(&self, session: &mut AdvancedSessionOperations) -> Result<()> {
        if session.no_tracking {
            return Ok(());
        }
        for includes in &self.inner.includes {
            session.register_includes_and_missing(includes);
        }
        for includes in &self.inner.counter_includes {
            session.register_counters_by_source(
                Some(&Value::Object(includes.counters.clone())),
                &includes.included_counter_names,
            )?;
        }
        for includes in &self.inner.time_series_includes {
            session.register_time_series(Some(&Value::Object(includes.clone())))?;
        }
        let Some(register) = self.inner.register else {
            return Ok(());
        };
        for item in &self.inner.items {
            if item.projection || item.revision {
                continue;
            }
            // C# reads `item.Result`, which fails for an item the server couldn't process.
            let doc = item.result()?;
            register(session, &item.id, doc, &item.raw_result)?;
        }
        Ok(())
    }
}

/// Port of `BatchFromServer.GetMetadataFromBlittable`.
fn metadata_from_document(document: &Value) -> Result<(Map<String, Value>, String, String)> {
    let Some(Value::Object(metadata)) = document.get(metadata::KEY) else {
        return Err(required("@metadata field"));
    };
    let Some(id) = metadata.get(metadata::ID).and_then(Value::as_str) else {
        return Err(required("@id field"));
    };
    let Some(change_vector) = metadata
        .get(metadata::CHANGE_VECTOR)
        .and_then(Value::as_str)
    else {
        return Err(required("@change-vector field"));
    };
    Ok((metadata.clone(), id.to_owned(), change_vector.to_owned()))
}

fn required(name: &str) -> Error {
    Error::invalid_operation(format!("Document must have a {name}."))
}

/// Port of `SubscriptionBatchBase<T>.Item`: one document of a batch.
pub struct SubscriptionBatchItem<T> {
    id: String,
    change_vector: String,
    projection: bool,
    revision: bool,
    exception_message: Option<String>,
    result: Option<Doc<T>>,
    metadata: Map<String, Value>,
    raw_result: Value,
}

impl<T: fmt::Debug> fmt::Debug for SubscriptionBatchItem<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SubscriptionBatchItem")
            .field("id", &self.id)
            .field("change_vector", &self.change_vector)
            .field("projection", &self.projection)
            .field("revision", &self.revision)
            .field("exception_message", &self.exception_message)
            .field("result", &self.result)
            .finish_non_exhaustive()
    }
}

impl<T> SubscriptionBatchItem<T> {
    /// Port of `Id`.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Port of `ChangeVector`.
    pub fn change_vector(&self) -> &str {
        &self.change_vector
    }

    /// Port of `Projection`: the subscription's query projects the document (`select`).
    pub fn is_projection(&self) -> bool {
        self.projection
    }

    /// Port of `Revision`: the item is a [`Revision`](super::Revision).
    pub fn is_revision(&self) -> bool {
        self.revision
    }

    /// Port of `ExceptionMessage`: why the server couldn't process the document (its
    /// subscription script failed), if it couldn't.
    pub fn exception_message(&self) -> Option<&str> {
        self.exception_message.as_deref()
    }

    /// Port of `Result`: the document. Fails like C# when the server couldn't process it.
    pub fn result(&self) -> Result<&Doc<T>> {
        if let Some(message) = &self.exception_message {
            return Err(Error::invalid_operation(format!(
                "Failed to process document {} with Change Vector {} because:\n{message}",
                self.id, self.change_vector
            )));
        }
        self.result
            .as_ref()
            .ok_or_else(|| Error::invalid_operation(format!("Document {} has no result", self.id)))
    }

    /// Port of `RawResult`: the document as the server sent it, `@metadata` included.
    pub fn raw_result(&self) -> &Value {
        &self.raw_result
    }

    /// Port of `RawMetadata` and `Metadata`: the document's metadata.
    pub fn metadata(&self) -> &Map<String, Value> {
        &self.metadata
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn batch_of(
        documents: &[Value],
        previous_change_vector: Option<&str>,
    ) -> SubscriptionBatch<Value> {
        let store = DocumentStore::builder()
            .urls(["http://127.0.0.1:1"])
            .database("db")
            .initialize()
            .unwrap();
        let executor = RequestExecutor::create_for_single_node_without_configuration_updates(
            "http://127.0.0.1:1",
            "db",
            None,
            store.conventions().clone(),
        )
        .unwrap();
        let messages = documents
            .iter()
            .map(|document| {
                serde_json::from_value(json!({"Type": "Data", "Data": document})).unwrap()
            })
            .collect();
        SubscriptionBatch::initialize(
            BatchFromServer {
                messages,
                ..BatchFromServer::default()
            },
            ItemOps::documents(),
            store,
            "db".into(),
            executor,
            previous_change_vector.map(str::to_owned),
        )
        .unwrap()
    }

    /// `SubscriptionBatchBase.InitializeAsync` assigns `LastSentChangeVectorInBatch` per
    /// document on a batch object the worker reuses, so an empty batch keeps the value.
    #[tokio::test]
    async fn the_last_change_vector_follows_csharp() {
        let document = |id: &str, change_vector: &str| json!({"@metadata": {"@id": id, "@change-vector": change_vector}});
        let first = batch_of(&[document("a/1", "A:1-x"), document("a/2", "A:2-x")], None);
        assert_eq!(first.number_of_items_in_batch(), 2);
        assert_eq!(first.last_sent_change_vector_in_batch(), Some("A:2-x"));

        let empty = batch_of(&[], first.last_sent_change_vector_in_batch());
        assert_eq!(empty.number_of_items_in_batch(), 0);
        assert_eq!(empty.last_sent_change_vector_in_batch(), Some("A:2-x"));

        let next = batch_of(&[document("a/3", "A:3-x")], Some("A:2-x"));
        assert_eq!(next.last_sent_change_vector_in_batch(), Some("A:3-x"));
        // The first batch of a connection has nothing to keep.
        assert_eq!(batch_of(&[], None).last_sent_change_vector_in_batch(), None);
    }

    #[test]
    fn reads_the_metadata_like_csharp() {
        let document =
            json!({"Name": "a", "@metadata": {"@id": "users/1", "@change-vector": "A:1-x"}});
        let (metadata, id, change_vector) = metadata_from_document(&document).unwrap();
        assert_eq!(id, "users/1");
        assert_eq!(change_vector, "A:1-x");
        assert_eq!(metadata.len(), 2);
        let error = metadata_from_document(&json!({"Name": "a"})).unwrap_err();
        assert_eq!(error.to_string(), "Document must have a @metadata field.");
        let error = metadata_from_document(&json!({"@metadata": {"@id": "a"}})).unwrap_err();
        assert_eq!(
            error.to_string(),
            "Document must have a @change-vector field."
        );
    }
}
