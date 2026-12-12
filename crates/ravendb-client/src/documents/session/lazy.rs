//! Port of the session's lazy operations: `AsyncDocumentSession.Lazy.cs` (and the merged
//! `DocumentSession.Lazy.cs`), `Operations/Lazy/ILazySessionOperations.cs`,
//! `Loaders/LazyMultiLoaderWithInclude.cs` and C#'s `Lazy<Task<T>>` results.
//!
//! A lazy operation is queued in the session and sent, with every other queued one, in a
//! single multi-get request the first time one of their values is needed
//! ([`Lazy::value`]) or when
//! [`execute_all_pending_lazy_operations`](EagerSessionOperations::execute_all_pending_lazy_operations)
//! runs.

use super::document::Document;
use super::in_memory_document_session_operations::id_key;
use super::operations::lazy::{
    DocMap, LazyConditionalLoadOperation, LazyLoadOperation, LazySlot, LazyStartsWithOperation,
    NOT_EXECUTED, OnEval,
};
use super::operations::load_operation::LoadOperation;
use super::operations::multi_get_operation;
use super::{
    AdvancedSessionOperations, ConditionalLoadResult, Doc, DocumentSession,
    ResponseTimeInformation, ResponseTimeItem,
};
use crate::constants::headers;
use crate::documents::commands::multi_get::GetRequest;
use crate::exceptions::{Error, Result};
use futures_util::future::BoxFuture;
use std::collections::HashMap;
use std::fmt;
use std::marker::PhantomData;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

static NEXT_SESSION_INSTANCE_ID: AtomicU64 = AtomicU64::new(1);

/// A process-unique id for a new session, so a [`Lazy`] can check it runs in its session.
pub(crate) fn next_session_instance_id() -> u64 {
    NEXT_SESSION_INSTANCE_ID.fetch_add(1, Ordering::Relaxed)
}

type Deferred<T> =
    Box<dyn for<'a> FnOnce(&'a mut AdvancedSessionOperations) -> BoxFuture<'a, Result<T>> + Send>;

/// Port of C#'s `Lazy<Task<T>>` from the session: a value computed the first time it is
/// asked for. Lazy operations of a session are sent together, in one request, when the
/// first of their values is needed.
///
/// Get the value with [`value`](Self::value), passing the session that created it (the
/// session can't be borrowed by the `Lazy` while you keep using it).
///
/// ```no_run
/// # use ravendb_client::Document;
/// # use serde::{Deserialize, Serialize};
/// # #[derive(Serialize, Deserialize, Document)]
/// # struct User { #[serde(default)] id: Option<String>, name: String }
/// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// let mut session = store.open_session()?;
/// let john = session.advanced().lazily().load::<User>("users/1");
/// let jane = session.advanced().lazily().load::<User>("users/2");
/// // One request loads both:
/// let john = john.value(&mut session).await?;
/// let jane = jane.value(&mut session).await?;
/// assert_eq!(session.advanced().number_of_requests(), 1);
/// # Ok(()) }
/// ```
#[must_use = "a lazy value is computed only when asked for"]
pub struct Lazy<T> {
    inner: Inner<T>,
}

enum Inner<T> {
    Ready(Result<T>),
    Pending {
        slot: Arc<LazySlot<T>>,
        session: u64,
    },
    Deferred {
        run: Deferred<T>,
        session: u64,
    },
}

impl<T> fmt::Debug for Lazy<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Lazy")
            .field("is_value_created", &self.is_value_created())
            .finish_non_exhaustive()
    }
}

impl<T> Lazy<T> {
    /// Port of `IsValueCreated`: the value is known without a request.
    pub fn is_value_created(&self) -> bool {
        match &self.inner {
            Inner::Ready(_) => true,
            Inner::Pending { slot, .. } => slot.is_set(),
            Inner::Deferred { .. } => false,
        }
    }
}

impl<T: Send + 'static> Lazy<T> {
    /// A lazy value that is already known.
    pub(crate) fn ready(value: T) -> Self {
        Self {
            inner: Inner::Ready(Ok(value)),
        }
    }

    /// A lazy value that fails with `error` (a lazy query whose builder recorded an error).
    pub(crate) fn failed(error: Error) -> Self {
        Self {
            inner: Inner::Ready(Err(error)),
        }
    }

    /// The value of a queued lazy operation (C#'s `AddLazyOperation`).
    pub(crate) fn pending(slot: Arc<LazySlot<T>>, session: &AdvancedSessionOperations) -> Self {
        Self {
            inner: Inner::Pending {
                slot,
                session: session.instance_id,
            },
        }
    }

    /// A value computed by the session when asked for, without the multi-get (C#'s
    /// `new Lazy<Task<T>>(() => LoadAsync<T>(id))` for documents already in the session).
    pub(crate) fn deferred<F>(session: &AdvancedSessionOperations, run: F) -> Self
    where
        F: for<'a> FnOnce(&'a mut AdvancedSessionOperations) -> BoxFuture<'a, Result<T>>
            + Send
            + 'static,
    {
        Self {
            inner: Inner::Deferred {
                run: Box::new(run),
                session: session.instance_id,
            },
        }
    }

    /// Port of `Value`: the value, after running the session's pending lazy operations
    /// (all of them, in one request) if this one hasn't run yet.
    ///
    /// `session` must be the session that created the lazy value (a
    /// [`DocumentSession`] or its [`AdvancedSessionOperations`]); another session fails
    /// with [`Error::InvalidOperation`]. So does a lazy operation the session dropped
    /// ([`clear`](AdvancedSessionOperations::clear)) before it ran.
    pub fn value<'a, S>(self, session: &'a mut S) -> impl Future<Output = Result<T>> + Send + 'a
    where
        S: AsMut<AdvancedSessionOperations> + ?Sized,
        T: 'a,
    {
        let session = session.as_mut();
        async move {
            match self.inner {
                Inner::Ready(value) => value,
                Inner::Pending { slot, session: id } => {
                    if let Some(value) = slot.take() {
                        return value;
                    }
                    check_session(session, id)?;
                    session
                        .execute_all_pending_lazy_operations_internal()
                        .await?;
                    slot.take()
                        .unwrap_or_else(|| Err(Error::invalid_operation(NOT_EXECUTED)))
                }
                Inner::Deferred { run, session: id } => {
                    check_session(session, id)?;
                    run(session).await
                }
            }
        }
    }
}

fn check_session(session: &AdvancedSessionOperations, id: u64) -> Result<()> {
    if session.instance_id == id {
        Ok(())
    } else {
        Err(Error::invalid_operation(
            "This lazy value belongs to another session: pass the session that created it.",
        ))
    }
}

impl AsMut<AdvancedSessionOperations> for AdvancedSessionOperations {
    fn as_mut(&mut self) -> &mut AdvancedSessionOperations {
        self
    }
}

impl AsMut<AdvancedSessionOperations> for DocumentSession {
    fn as_mut(&mut self) -> &mut AdvancedSessionOperations {
        &mut self.advanced
    }
}

impl AdvancedSessionOperations {
    /// Port of `Advanced.Lazily`: loads that run later, together, in one request.
    pub fn lazily(&mut self) -> LazySessionOperations<'_> {
        LazySessionOperations { session: self }
    }

    /// Port of `Advanced.Eagerly`: runs the pending lazy operations now.
    pub fn eagerly(&mut self) -> EagerSessionOperations<'_> {
        EagerSessionOperations { session: self }
    }

    /// Port of `ExecuteAllPendingLazyOperationsAsync`.
    pub(crate) async fn execute_all_pending_lazy_operations_internal(
        &mut self,
    ) -> Result<ResponseTimeInformation> {
        let pending = std::mem::take(&mut self.pending_lazy_operations);
        let mut operations = Vec::with_capacity(pending.len());
        let mut requests = Vec::with_capacity(pending.len());
        let mut answered = Vec::new();
        let mut pending = pending.into_iter();
        while let Some(mut operation) = pending.next() {
            match operation.operation.create_request(self) {
                Ok(Some(request)) => {
                    requests.push(request);
                    operations.push(operation);
                }
                // The session already has the result: no request for this one.
                Ok(None) => answered.push(operation),
                Err(error) => {
                    for operation in operations.iter().chain(&answered).chain(pending.as_slice()) {
                        operation.slot.fail(&error);
                    }
                    operation.slot.fail(&error);
                    return Err(error);
                }
            }
        }
        for operation in &answered {
            operation.slot.evaluate();
        }
        if requests.is_empty() {
            return Ok(ResponseTimeInformation::default());
        }
        let started = Instant::now();
        let mut information = ResponseTimeInformation::default();
        loop {
            match self
                .execute_lazy_operations_single_step(
                    &mut information,
                    &requests,
                    &mut operations,
                    started,
                )
                .await
            {
                Ok(true) => tokio::time::sleep(Duration::from_millis(100)).await,
                Ok(false) => break,
                Err(error) => {
                    for operation in &operations {
                        operation.slot.fail(&error);
                    }
                    return Err(error);
                }
            }
        }
        information.compute_server_total();
        for operation in &operations {
            operation.slot.evaluate();
        }
        information.total_client_duration = started.elapsed();
        Ok(information)
    }

    /// Port of `ExecuteLazyOperationsSingleStep`: `true` when an operation asks for a retry.
    async fn execute_lazy_operations_single_step(
        &mut self,
        information: &mut ResponseTimeInformation,
        requests: &[GetRequest],
        operations: &mut [super::operations::lazy::PendingLazyOperation],
        started: Instant,
    ) -> Result<bool> {
        let mut command = multi_get_operation::create_request(self, requests.to_vec());
        let executor = Arc::clone(&self.request_executor);
        executor
            .execute(&mut command, Some(&self.session_info))
            .await?;
        let aggressively_cached = command.aggressively_cached();
        let responses = crate::http::RavenCommand::into_result(command);
        if !aggressively_cached {
            self.increment_request_count()?;
        }
        for (index, operation) in operations.iter_mut().enumerate() {
            let Some(response) = responses.get(index) else {
                return Err(Error::invalid_operation(format!(
                    "The multi-get response has no result for request {index}."
                )));
            };
            let mut response = response.clone();
            response.elapsed = started.elapsed();
            let total = response
                .header(headers::REQUEST_TIME)
                .and_then(|value| value.trim().parse::<u64>().ok())
                .unwrap_or_default();
            information.duration_breakdown.push(ResponseTimeItem {
                url: requests[index].url_and_query(),
                duration: Duration::from_millis(total),
            });
            if response.request_has_errors() {
                let body = response
                    .result
                    .as_ref()
                    .map(|raw| raw.get().to_owned())
                    .unwrap_or_default();
                return Err(Error::invalid_operation(format!(
                    "Got an error from server, status code: {}\n{body}",
                    response.status_code.as_u16()
                )));
            }
            operation.operation.handle_response(self, &response)?;
            if operation.operation.requires_retry() {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

/// Port of `IAsyncLazySessionOperations`: from
/// [`AdvancedSessionOperations::lazily`]. Each method queues a lazy operation and returns
/// its [`Lazy`] value.
pub struct LazySessionOperations<'s> {
    pub(crate) session: &'s mut AdvancedSessionOperations,
}

impl fmt::Debug for LazySessionOperations<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LazySessionOperations")
            .finish_non_exhaustive()
    }
}

impl<'s> LazySessionOperations<'s> {
    /// Port of `Lazily.LoadAsync<T>(id)`: the entity with this id (`None` if there is no
    /// such document). An entity already in the session is returned without a request.
    pub fn load<T: Document>(self, id: impl Into<String>) -> Lazy<Option<Doc<T>>> {
        self.load_internal(id.into(), None)
    }

    /// Port of `Lazily.LoadAsync<T>(id, onEval)`: [`load`](Self::load), calling `on_eval`
    /// with the result when the lazy operations run.
    pub fn load_with<T, F>(self, id: impl Into<String>, on_eval: F) -> Lazy<Option<Doc<T>>>
    where
        T: Document,
        F: FnOnce(&Option<Doc<T>>) + Send + 'static,
    {
        self.load_internal(id.into(), Some(Box::new(on_eval)))
    }

    fn load_internal<T: Document>(
        self,
        id: String,
        on_eval: Option<OnEval<Option<Doc<T>>>>,
    ) -> Lazy<Option<Doc<T>>> {
        let session = self.session;
        if id.trim().is_empty() {
            return Lazy::ready(None);
        }
        if session.is_loaded(&id) {
            return Lazy::deferred(session, move |session| {
                Box::pin(async move {
                    let operation = session.load_documents(vec![id], Vec::new()).await?;
                    operation.get_document(session)
                })
            });
        }
        let operation = match LoadOperation::new(session, vec![id.clone()], Vec::new()) {
            Ok(operation) => operation,
            Err(error) => {
                return Lazy {
                    inner: Inner::Ready(Err(error)),
                };
            }
        };
        let slot = LazySlot::new();
        if let Some(on_eval) = on_eval {
            slot.set_on_eval(on_eval);
        }
        let lazy = LazyLoadOperation::<T>::single(operation, Arc::clone(&slot));
        session.add_lazy_operation(Box::new(lazy), slot)
    }

    /// Port of `Lazily.LoadAsync<T>(ids)`: each requested id with its entity (`None` for
    /// missing documents).
    pub fn load_many<T, I, S>(self, ids: I) -> Lazy<HashMap<String, Option<Doc<T>>>>
    where
        T: Document,
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.load_many_internal(ids.into_iter().map(Into::into).collect(), Vec::new(), None)
    }

    /// Port of `Lazily.LoadAsync<T>(ids, onEval)`.
    pub fn load_many_with<T, I, S, F>(
        self,
        ids: I,
        on_eval: F,
    ) -> Lazy<HashMap<String, Option<Doc<T>>>>
    where
        T: Document,
        I: IntoIterator<Item = S>,
        S: Into<String>,
        F: FnOnce(&HashMap<String, Option<Doc<T>>>) + Send + 'static,
    {
        self.load_many_internal(
            ids.into_iter().map(Into::into).collect(),
            Vec::new(),
            Some(Box::new(on_eval)),
        )
    }

    /// Port of `LazyAsyncLoadInternal`.
    fn load_many_internal<T: Document>(
        self,
        ids: Vec<String>,
        includes: Vec<String>,
        on_eval: Option<OnEval<DocMap<T>>>,
    ) -> Lazy<HashMap<String, Option<Doc<T>>>> {
        let session = self.session;
        if session.check_if_id_already_included(&ids, &includes) {
            return Lazy::deferred(session, move |session| {
                Box::pin(async move {
                    let operation = session.load_documents(ids, Vec::new()).await?;
                    operation.get_documents(session)
                })
            });
        }
        let operation = match LoadOperation::new(session, ids, includes) {
            Ok(operation) => operation,
            Err(error) => {
                return Lazy {
                    inner: Inner::Ready(Err(error)),
                };
            }
        };
        let slot = LazySlot::new();
        if let Some(on_eval) = on_eval {
            slot.set_on_eval(on_eval);
        }
        let lazy = LazyLoadOperation::<T>::many(operation, Arc::clone(&slot));
        session.add_lazy_operation(Box::new(lazy), slot)
    }

    /// Port of `Lazily.Include(path)`: lazy loads that also include the documents at
    /// `path`.
    pub fn include(self, path: impl Into<String>) -> LazyMultiLoaderWithInclude<'s> {
        LazyMultiLoaderWithInclude {
            session: self.session,
            includes: vec![path.into()],
        }
    }

    /// Port of `Lazily.LoadStartingWithAsync<T>(idPrefix, …)`: the entities whose ids
    /// start with `id_prefix`. Set the other parameters on the returned builder, then
    /// call [`lazily`](LazyLoadStartingWithBuilder::lazily) to queue it.
    pub fn load_starting_with<T: Document>(
        self,
        id_prefix: impl Into<String>,
    ) -> LazyLoadStartingWithBuilder<'s, T> {
        LazyLoadStartingWithBuilder {
            session: self.session,
            operation: LazyStartsWithOperation::new(id_prefix.into()),
            _type: PhantomData,
        }
    }

    /// Port of `Lazily.ConditionalLoadAsync<T>(id, changeVector)`: the entity if its change
    /// vector differs from `change_vector` (see
    /// [`AdvancedSessionOperations::conditional_load`]).
    pub fn conditional_load<T: Document>(
        self,
        id: impl Into<String>,
        change_vector: impl Into<String>,
    ) -> Lazy<ConditionalLoadResult<T>> {
        let session = self.session;
        let id = id.into();
        let change_vector = change_vector.into();
        if id.is_empty() {
            return Lazy {
                inner: Inner::Ready(Err(Error::invalid_argument("id cannot be null"))),
            };
        }
        if session.is_loaded(&id) {
            return Lazy::deferred(session, move |session| {
                Box::pin(async move {
                    let operation = session.load_documents(vec![id], Vec::new()).await?;
                    let entity: Option<Doc<T>> = operation.get_document(session)?;
                    let Some(entity) = entity else {
                        return Ok(ConditionalLoadResult {
                            entity: None,
                            change_vector: None,
                        });
                    };
                    let change_vector = session.change_vector_for(&entity)?;
                    Ok(ConditionalLoadResult {
                        entity: Some(entity),
                        change_vector,
                    })
                })
            });
        }
        if change_vector.is_empty() {
            return Lazy {
                inner: Inner::Ready(Err(Error::invalid_operation(format!(
                    "The requested document with id '{id} is not loaded into the session and could not conditional load when changeVector is null or empty."
                )))),
            };
        }
        let slot = LazySlot::new();
        let lazy = LazyConditionalLoadOperation::<T>::new(id, change_vector, Arc::clone(&slot));
        session.add_lazy_operation(Box::new(lazy), slot)
    }
}

/// Port of `LazyMultiLoaderWithInclude<T>`: from [`LazySessionOperations::include`].
#[must_use = "call load or load_many"]
pub struct LazyMultiLoaderWithInclude<'s> {
    session: &'s mut AdvancedSessionOperations,
    includes: Vec<String>,
}

impl fmt::Debug for LazyMultiLoaderWithInclude<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LazyMultiLoaderWithInclude")
            .field("includes", &self.includes)
            .finish_non_exhaustive()
    }
}

impl<'s> LazyMultiLoaderWithInclude<'s> {
    /// Port of `Include(path)`: another path to include.
    pub fn include(mut self, path: impl Into<String>) -> Self {
        self.includes.push(path.into());
        self
    }

    /// Port of `Load<T>(id)`.
    pub fn load<T: Document>(self, id: impl Into<String>) -> Lazy<Option<Doc<T>>> {
        let id = id.into();
        let key = id.clone();
        let session = self.session;
        let lazy = LazySessionOperations { session }.load_many_internal::<T>(
            vec![id],
            self.includes,
            None,
        );
        map_lazy(lazy, move |mut results| {
            results
                .remove(&key)
                .or_else(|| {
                    let wanted = id_key(&key);
                    results
                        .into_iter()
                        .find(|(id, _)| id_key(id) == wanted)
                        .map(|(_, doc)| doc)
                })
                .flatten()
        })
    }

    /// Port of `Load<T>(ids)`.
    pub fn load_many<T, I, S>(self, ids: I) -> Lazy<HashMap<String, Option<Doc<T>>>>
    where
        T: Document,
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        LazySessionOperations {
            session: self.session,
        }
        .load_many_internal(
            ids.into_iter().map(Into::into).collect(),
            self.includes,
            None,
        )
    }
}

/// A lazy value computed from another.
fn map_lazy<T, U, F>(lazy: Lazy<T>, f: F) -> Lazy<U>
where
    T: Send + 'static,
    U: Send + 'static,
    F: FnOnce(T) -> U + Send + 'static,
{
    match lazy.inner {
        Inner::Ready(value) => Lazy {
            inner: Inner::Ready(value.map(f)),
        },
        Inner::Pending { slot, session } => Lazy {
            inner: Inner::Deferred {
                run: Box::new(move |advanced| {
                    Box::pin(async move {
                        let lazy = Lazy {
                            inner: Inner::Pending { slot, session },
                        };
                        lazy.value(advanced).await.map(f)
                    })
                }),
                session,
            },
        },
        Inner::Deferred { run, session } => Lazy {
            inner: Inner::Deferred {
                run: Box::new(move |advanced| Box::pin(async move { run(advanced).await.map(f) })),
                session,
            },
        },
    }
}

/// A lazy load by id prefix: [`LazySessionOperations::load_starting_with`].
#[must_use = "call lazily() to queue the load"]
pub struct LazyLoadStartingWithBuilder<'s, T> {
    session: &'s mut AdvancedSessionOperations,
    operation: LazyStartsWithOperation<T>,
    _type: PhantomData<fn() -> T>,
}

impl<T> fmt::Debug for LazyLoadStartingWithBuilder<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LazyLoadStartingWithBuilder")
            .finish_non_exhaustive()
    }
}

impl<T: Document> LazyLoadStartingWithBuilder<'_, T> {
    /// Port of `matches`: only ids whose part after the prefix matches these `|`-separated
    /// patterns.
    pub fn matches(mut self, matches: impl Into<String>) -> Self {
        self.operation.matches = Some(matches.into());
        self
    }

    /// Port of `exclude`: leaves out ids matching these `|`-separated patterns.
    pub fn exclude(mut self, exclude: impl Into<String>) -> Self {
        self.operation.exclude = Some(exclude.into());
        self
    }

    /// Port of `start` (default 0).
    pub fn start(mut self, start: i32) -> Self {
        self.operation.start = start;
        self
    }

    /// Port of `pageSize` (default 25).
    pub fn page_size(mut self, page_size: i32) -> Self {
        self.operation.page_size = page_size;
        self
    }

    /// Port of `startAfter`.
    pub fn start_after(mut self, start_after: impl Into<String>) -> Self {
        self.operation.start_after = Some(start_after.into());
        self
    }

    /// Queues the load: each matching id with its entity (`None` for documents deleted in
    /// the session).
    pub fn lazily(self) -> Lazy<HashMap<String, Option<Doc<T>>>> {
        let slot = LazySlot::new();
        let mut operation = self.operation;
        operation.slot = Some(Arc::clone(&slot));
        self.session.add_lazy_operation(Box::new(operation), slot)
    }
}

/// Port of `IEagerSessionOperations`: from [`AdvancedSessionOperations::eagerly`].
pub struct EagerSessionOperations<'s> {
    pub(crate) session: &'s mut AdvancedSessionOperations,
}

impl fmt::Debug for EagerSessionOperations<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EagerSessionOperations")
            .finish_non_exhaustive()
    }
}

impl EagerSessionOperations<'_> {
    /// Port of `ExecuteAllPendingLazyOperationsAsync`: sends the pending lazy operations in
    /// one multi-get request (none when the session can answer them all) and sets their
    /// values. Counts as one request of the session, unless every response came from the
    /// aggressive cache.
    pub async fn execute_all_pending_lazy_operations(self) -> Result<ResponseTimeInformation> {
        self.session
            .execute_all_pending_lazy_operations_internal()
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_send<T: Send>(_: &T) {}

    #[test]
    fn lazy_futures_are_send() {
        let store = crate::DocumentStore::builder()
            .urls(["http://127.0.0.1:1"])
            .database("db")
            .initialize()
            .unwrap();
        let mut session = store.open_session().unwrap();
        let lazy: Lazy<Option<Doc<serde_json::Value>>> = Lazy::ready(None);
        assert!(lazy.is_value_created());
        assert_send(&lazy.value(&mut session));
        assert_send(
            &session
                .advanced()
                .eagerly()
                .execute_all_pending_lazy_operations(),
        );
    }

    #[tokio::test]
    async fn lazy_values_check_their_session() {
        let store = crate::DocumentStore::builder()
            .urls(["http://127.0.0.1:1"])
            .database("db")
            .initialize()
            .unwrap();
        let mut first = store.open_session().unwrap();
        let mut second = store.open_session().unwrap();
        let slot = LazySlot::<i32>::new();
        let lazy = Lazy::pending(Arc::clone(&slot), first.advanced());
        let error = lazy.value(&mut second).await.unwrap_err();
        assert!(error.to_string().contains("another session"), "{error}");

        // A lazy operation the session dropped reports it.
        let slot = LazySlot::<i32>::new();
        let lazy = Lazy::pending(Arc::clone(&slot), first.advanced());
        let error = lazy.value(&mut first).await.unwrap_err();
        assert!(error.to_string().contains("not executed"), "{error}");

        // A slot already set needs no session work.
        let slot = LazySlot::<i32>::new();
        slot.set(5);
        let lazy = Lazy::pending(Arc::clone(&slot), first.advanced());
        assert!(lazy.is_value_created());
        assert_eq!(lazy.value(&mut second).await.unwrap(), 5);
    }
}
