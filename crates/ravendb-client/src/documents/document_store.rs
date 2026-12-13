//! Port of `Raven.Client/Documents/DocumentStore.cs` and `DocumentStoreBase.cs` (with
//! `Extensions/DocumentStoreExtensions.GetDatabase`).
//!
//! Initialization, request executors per database, the operation executors,
//! `SetRequestTimeout`, the store's own events, the HiLo id generator, `Changes` (with the
//! cache eviction behind `AggressivelyCacheFor`) and `close`. Sessions and their events are
//! opened and registered in `documents::session` (`open_session`, `on_before_store`, …).
//! The other store methods live with the modules that own them: `bulk_insert`, `smuggler`,
//! `subscriptions`, `time_series`, `aggressively_cache_for` and `execute_index`
//! ([`documents::indexes`](crate::documents::indexes)).

use crate::documents::changes::{
    ChangesFactory, DatabaseChanges, DatabaseChangesOptions, EvictItemsFromCacheBasedOnChanges,
    SingleNodeDatabaseChanges,
};
use crate::documents::conventions::DocumentConventions;
use crate::documents::events::{Event, EventRegistration};
use crate::documents::identity::MultiDatabaseHiLoIdGenerator;
use crate::documents::operations::{MaintenanceOperationExecutor, OperationExecutor};
use crate::documents::session::events::StoreSessionEvents;
use crate::documents::subscriptions::SubscriptionRegistry;
use crate::exceptions::{Error, Result};
use crate::http::request_executor::validate_urls;
use crate::http::{Certificate, ClusterRequestExecutor, RequestExecutor};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

/// The entry point to a RavenDB database: holds the server URLs, the default database, the
/// conventions and one [`RequestExecutor`] per database.
///
/// Create one per application with [`DocumentStore::builder`]; clones are cheap and share
/// everything.
///
/// ```no_run
/// use ravendb_client::DocumentStore;
///
/// # async fn demo() -> ravendb_client::Result<()> {
/// let store = DocumentStore::builder()
///     .urls(["http://localhost:8080"])
///     .database("Northwind")
///     .initialize()?;
/// let names = store
///     .maintenance()
///     .server()
///     .send(ravendb_client::server_wide::operations::GetDatabaseNamesOperation::new(0, 25))
///     .await?;
/// store.close().await;
/// # Ok(()) }
/// ```
#[derive(Debug, Clone)]
pub struct DocumentStore {
    inner: Arc<StoreInner>,
}

#[derive(Debug)]
struct StoreInner {
    urls: Vec<String>,
    database: Option<String>,
    conventions: DocumentConventions,
    certificate: Option<Certificate>,
    identifier: Option<String>,
    request_executors: Mutex<HashMap<String, Arc<RequestExecutor>>>,
    cluster_request_executor: Mutex<Option<ClusterRequestExecutor>>,
    /// The executors of `ServerOperationExecutor::for_node`, by lowercase node tag (C#'s
    /// `ServerOperationExecutor._cache`).
    server_node_executors: Mutex<HashMap<String, (String, ClusterRequestExecutor)>>,
    events: StoreEvents,
    closing: AtomicBool,
    disposed: AtomicBool,
    /// Port of `_asyncMultiDbHiLo`: `None` when the conventions brought their own id
    /// generator.
    hilo_id_generator: Option<Arc<MultiDatabaseHiLoIdGenerator>>,
    /// Port of `_databaseChanges`.
    database_changes: Mutex<HashMap<DatabaseChangesOptions, DatabaseChanges>>,
    /// Port of `_aggressiveCacheChanges`, by lowercase database name.
    aggressive_cache_changes: Mutex<HashMap<String, Arc<EvictItemsFromCacheBasedOnChanges>>>,
    /// The session events registered on the store (C#'s `OnBeforeStore`, …).
    session_events: StoreSessionEvents,
    /// Port of `_lastRaftIndexPerDatabase`, by lower-cased database name.
    last_transaction_index: Mutex<HashMap<String, i64>>,
    /// Port of `Subscriptions._subscriptions`: the open subscription workers.
    subscriptions: SubscriptionRegistry,
}

/// A store reference that doesn't keep the store alive, for the store's own HiLo generator.
#[derive(Debug, Clone)]
pub(crate) struct WeakDocumentStore {
    inner: Weak<StoreInner>,
}

impl WeakDocumentStore {
    pub(crate) fn upgrade(&self) -> Option<DocumentStore> {
        self.inner.upgrade().map(|inner| DocumentStore { inner })
    }
}

#[derive(Debug)]
struct StoreEvents {
    before_close: Event<DocumentStore>,
    after_close: Event<DocumentStore>,
    request_executor_created: Event<RequestExecutor>,
}

/// Builds a [`DocumentStore`]; see [`DocumentStore::builder`].
#[derive(Debug, Clone, Default)]
#[must_use]
pub struct DocumentStoreBuilder {
    urls: Vec<String>,
    database: Option<String>,
    conventions: Option<DocumentConventions>,
    certificate: Option<Certificate>,
    identifier: Option<String>,
}

impl DocumentStoreBuilder {
    /// Port of `Urls`: the URLs of the cluster's nodes (one is enough; the others are
    /// learned from the topology).
    pub fn urls<I, S>(mut self, urls: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.urls = urls.into_iter().map(Into::into).collect();
        self
    }

    /// Port of `Database`: the default database.
    pub fn database(mut self, database: impl Into<String>) -> Self {
        self.database = Some(database.into());
        self
    }

    /// Port of `Conventions`.
    pub fn conventions(mut self, conventions: DocumentConventions) -> Self {
        self.conventions = Some(conventions);
        self
    }

    /// Port of `Certificate`: the client certificate for a secured server.
    pub fn certificate(mut self, certificate: Certificate) -> Self {
        self.certificate = Some(certificate);
        self
    }

    /// Port of `Identifier`: a name for the store in logs.
    pub fn identifier(mut self, identifier: impl Into<String>) -> Self {
        self.identifier = Some(identifier.into());
        self
    }

    /// Port of `Initialize`: validates the settings (URLs are absolute, without a mix of HTTP
    /// and HTTPS, and HTTPS when there is a certificate) and creates the store. No requests
    /// are sent until the store is used.
    pub fn initialize(self) -> Result<DocumentStore> {
        // Port of AssertValidConfiguration.
        if self.urls.is_empty() {
            return Err(Error::invalid_argument(
                "Document store URLs cannot be empty",
            ));
        }
        let urls = validate_urls(&self.urls, self.certificate.as_ref())?;
        let conventions = self.conventions.unwrap_or_default();
        Ok(DocumentStore {
            inner: Arc::new_cyclic(|store| {
                // Port of Initialize: the HiLo generator becomes the document id generator
                // unless the conventions have one ("don't overwrite what the user is doing").
                let (conventions, hilo_id_generator) =
                    if conventions.has_async_document_id_generator() {
                        (conventions, None)
                    } else {
                        let generator =
                            Arc::new(MultiDatabaseHiLoIdGenerator::for_store(WeakDocumentStore {
                                inner: store.clone(),
                            }));
                        let hilo = generator.clone();
                        let conventions =
                            conventions.with_document_id_generator(move |database, entity| {
                                Box::pin(hilo.generate_document_id(Some(database), entity))
                            });
                        (conventions, Some(generator))
                    };
                StoreInner {
                    urls,
                    database: self.database,
                    conventions,
                    certificate: self.certificate,
                    identifier: self.identifier,
                    request_executors: Mutex::new(HashMap::new()),
                    cluster_request_executor: Mutex::new(None),
                    server_node_executors: Mutex::new(HashMap::new()),
                    events: StoreEvents {
                        before_close: Event::new(),
                        after_close: Event::new(),
                        request_executor_created: Event::new(),
                    },
                    closing: AtomicBool::new(false),
                    disposed: AtomicBool::new(false),
                    hilo_id_generator,
                    database_changes: Mutex::new(HashMap::new()),
                    aggressive_cache_changes: Mutex::new(HashMap::new()),
                    session_events: StoreSessionEvents::default(),
                    last_transaction_index: Mutex::new(HashMap::new()),
                    subscriptions: SubscriptionRegistry::default(),
                }
            }),
        })
    }
}

/// Restores a request executor's previous default timeout when dropped; returned by
/// [`DocumentStore::set_request_timeout`] (C# returns an `IDisposable`).
#[derive(Debug)]
#[must_use = "the previous timeout is restored when the guard is dropped"]
pub struct RequestTimeoutGuard {
    executor: Arc<RequestExecutor>,
    previous: Option<Duration>,
}

impl Drop for RequestTimeoutGuard {
    fn drop(&mut self) {
        // The previous value was accepted before, so this can't fail.
        let _ = self.executor.set_default_timeout(self.previous);
    }
}

impl DocumentStore {
    /// A builder for a store.
    pub fn builder() -> DocumentStoreBuilder {
        DocumentStoreBuilder::default()
    }

    /// Port of `Urls`, without trailing slashes.
    pub fn urls(&self) -> &[String] {
        &self.inner.urls
    }

    /// Port of `Database`: the default database.
    pub fn database(&self) -> Option<&str> {
        self.inner.database.as_deref()
    }

    /// Port of `Conventions`.
    pub fn conventions(&self) -> &DocumentConventions {
        &self.inner.conventions
    }

    /// Port of `Certificate`.
    pub fn certificate(&self) -> Option<&Certificate> {
        self.inner.certificate.as_ref()
    }

    /// Port of `Identifier`: the configured identifier, or the URLs and database.
    pub fn identifier(&self) -> String {
        if let Some(identifier) = &self.inner.identifier {
            return identifier.clone();
        }
        let urls = self.inner.urls.join(",");
        match &self.inner.database {
            Some(database) => format!("{urls} (DB: {database})"),
            None => urls,
        }
    }

    /// Port of `GetRequestExecutor`: the request executor for `database` (the default
    /// database when `None`), created on first use and shared afterwards. Database names are
    /// case-insensitive.
    pub fn request_executor(&self, database: Option<&str>) -> Result<Arc<RequestExecutor>> {
        self.assert_not_disposed()?;
        let database = self.get_database(database)?;
        let key = database.to_lowercase();
        let executor = {
            let mut executors = lock(&self.inner.request_executors);
            if let Some(executor) = executors.get(&key) {
                return Ok(executor.clone());
            }
            let conventions = self.inner.conventions.clone();
            let certificate = self.inner.certificate.clone();
            let executor = if conventions.disable_topology_updates() {
                RequestExecutor::create_for_single_node_with_configuration_updates(
                    &self.inner.urls[0],
                    database,
                    certificate,
                    conventions,
                )?
            } else {
                RequestExecutor::create(&self.inner.urls, database, certificate, conventions)?
            };
            // RegisterEvents(requestExecutor): the request events (OnBeforeRequest, …) are
            // registered on the executor itself, for every executor through
            // `on_request_executor_created`.
            // Operation handles from this executor follow their operation through the
            // store's Changes API (C#'s `Operation(…, changes: () => store.Changes(…), …)`).
            let store = Arc::downgrade(&self.inner);
            let changes_database = database.to_owned();
            executor.set_changes_factory(ChangesFactory::new(move |node_tag| {
                let store = store
                    .upgrade()
                    .map(|inner| DocumentStore { inner })
                    .ok_or_else(|| {
                        Error::invalid_operation(
                            "The document store has already been disposed and cannot be used",
                        )
                    })?;
                store.changes_for_node(Some(&changes_database), node_tag)
            }));
            executors.insert(key, executor.clone());
            executor
        };
        self.inner.events.request_executor_created.invoke(&executor);
        Ok(executor)
    }

    /// The cluster request executor for server operations (C#'s `ServerOperationExecutor`
    /// creates it per store).
    pub(crate) fn cluster_request_executor(&self) -> Result<ClusterRequestExecutor> {
        self.assert_not_disposed()?;
        let mut guard = lock(&self.inner.cluster_request_executor);
        if let Some(executor) = &*guard {
            return Ok(executor.clone());
        }
        let conventions = self.inner.conventions.clone();
        let certificate = self.inner.certificate.clone();
        let executor = if conventions.disable_topology_updates() {
            ClusterRequestExecutor::create_for_single_node(
                &self.inner.urls[0],
                certificate,
                conventions,
            )?
        } else {
            ClusterRequestExecutor::create(&self.inner.urls, certificate, conventions)?
        };
        *guard = Some(executor.clone());
        Ok(executor)
    }

    /// The cached executor of `ServerOperationExecutor::for_node` for `node_tag`, with the
    /// node's tag as the topology spells it.
    pub(crate) fn server_executor_for_node(
        &self,
        node_tag: &str,
    ) -> Option<(String, ClusterRequestExecutor)> {
        lock(&self.inner.server_node_executors)
            .get(&node_tag.to_lowercase())
            .cloned()
    }

    /// Caches the executor of `ServerOperationExecutor::for_node` for `node_tag`; if another
    /// call cached one first, that one is kept and returned (C#'s `GetOrAdd`).
    pub(crate) fn add_server_executor_for_node(
        &self,
        node_tag: &str,
        executor: ClusterRequestExecutor,
    ) -> Result<ClusterRequestExecutor> {
        self.assert_not_disposed()?;
        let mut executors = lock(&self.inner.server_node_executors);
        let (_, cached) = executors
            .entry(node_tag.to_lowercase())
            .or_insert_with(|| (node_tag.to_owned(), executor.clone()));
        if !Arc::ptr_eq(cached.executor(), executor.executor()) {
            executor.close();
        }
        Ok(cached.clone())
    }

    /// Port of `Changes(database)`: the Changes API of `database` (the default database when
    /// `None`), created on first use and shared afterwards; the WebSocket opens on first use.
    ///
    /// The store closes it when the store closes. Closing it yourself (or a failure it can't
    /// recover from, such as a deleted database) makes the store forget it, so the next call
    /// returns new changes.
    pub fn changes(&self, database: Option<&str>) -> Result<DatabaseChanges> {
        self.changes_internal(database, None)
    }

    /// Port of `Changes(database, nodeTag)`: the Changes API of `database` (the default
    /// database when `None`) on the node `node_tag` only, which adds the status changes of the
    /// operations running on that node.
    pub fn changes_for_node(
        &self,
        database: Option<&str>,
        node_tag: &str,
    ) -> Result<SingleNodeDatabaseChanges> {
        if node_tag.trim().is_empty() {
            return Err(Error::invalid_argument(
                "Value cannot be null. (Parameter 'nodeTag')",
            ));
        }
        self.changes_internal(database, Some(node_tag))
            .map(SingleNodeDatabaseChanges::new)
    }

    /// Port of `ChangesInternal` and `CreateDatabaseChanges`.
    fn changes_internal(
        &self,
        database: Option<&str>,
        node_tag: Option<&str>,
    ) -> Result<DatabaseChanges> {
        self.assert_not_disposed()?;
        let database = self.get_database(database)?;
        let key = DatabaseChangesOptions::new(database, node_tag);
        if let Some(changes) = lock(&self.inner.database_changes).get(&key) {
            return Ok(changes.clone());
        }
        // Outside the lock: creating the executor runs the user's handlers.
        let executor = self.request_executor(Some(database))?;
        let mut all = lock(&self.inner.database_changes);
        let store = Arc::downgrade(&self.inner);
        let forget = key.clone();
        let changes = all.entry(key).or_insert_with(|| {
            DatabaseChanges::new(
                executor,
                database.to_owned(),
                node_tag.map(str::to_owned),
                Some(Box::new(move |id| {
                    if let Some(store) = store.upgrade() {
                        let mut all = lock(&store.database_changes);
                        if all.get(&forget).is_some_and(|changes| changes.id() == id) {
                            all.remove(&forget);
                        }
                    }
                })),
            )
        });
        Ok(changes.clone())
    }

    /// Port of `ListenToChangesAndUpdateTheCacheAsync`: starts invalidating the aggressive
    /// cache of `database` from its changes, and waits until that works. The hook of
    /// `AggressivelyCacheFor` in `TrackChanges` mode.
    pub(crate) async fn listen_to_changes_and_update_the_cache(
        &self,
        database: &str,
    ) -> Result<()> {
        self.assert_not_disposed()?;
        let key = database.to_lowercase();
        let existing = lock(&self.inner.aggressive_cache_changes)
            .get(&key)
            .cloned();
        let evict = match existing {
            Some(evict) => evict,
            None => {
                let executor = self.request_executor(Some(database))?;
                let store = Arc::downgrade(&self.inner);
                let forget = key.clone();
                let mut all = lock(&self.inner.aggressive_cache_changes);
                all.entry(key)
                    .or_insert_with(|| {
                        let changes = DatabaseChanges::for_aggressive_cache(
                            executor.clone(),
                            database.to_owned(),
                            Some(Box::new(move |_| {
                                if let Some(store) = store.upgrade() {
                                    lock(&store.aggressive_cache_changes).remove(&forget);
                                }
                            })),
                        );
                        Arc::new(EvictItemsFromCacheBasedOnChanges::new(executor, changes))
                    })
                    .clone()
            }
        };
        evict.ensure_connected().await
    }

    /// Port of `Operations`: sends operations to the default database.
    pub fn operations(&self) -> OperationExecutor {
        OperationExecutor::new(self.clone(), None)
    }

    /// Port of `Maintenance`: sends maintenance operations to the default database, and
    /// server operations through [`server`](MaintenanceOperationExecutor::server).
    pub fn maintenance(&self) -> MaintenanceOperationExecutor {
        MaintenanceOperationExecutor::new(self.clone(), None, None)
    }

    /// Port of `HiLoIdGenerator`: the store's HiLo id generator. Fails when the conventions
    /// brought their own `async_document_id_generator`.
    pub fn hilo_id_generator(&self) -> Result<&MultiDatabaseHiLoIdGenerator> {
        self.inner.hilo_id_generator.as_deref().ok_or_else(|| {
            Error::invalid_operation(
                "Overwriting async_document_id_generator convention does not allow usage of default HiLo generator, you should use your own one.",
            )
        })
    }

    /// Port of `SetRequestTimeout`: changes the default timeout of `database`'s request
    /// executor (the default database when `None`) until the returned guard is dropped.
    ///
    /// Fails if `timeout` is longer than the conventions' `global_http_client_timeout`.
    pub fn set_request_timeout(
        &self,
        timeout: Duration,
        database: Option<&str>,
    ) -> Result<RequestTimeoutGuard> {
        let executor = self.request_executor(database)?;
        let previous = executor.default_timeout();
        executor.set_default_timeout(Some(timeout))?;
        Ok(RequestTimeoutGuard { executor, previous })
    }

    /// Port of the `BeforeDispose` event: `handler` runs at the start of
    /// [`close`](Self::close), while the store still works.
    pub fn on_before_close(
        &self,
        handler: impl Fn(&DocumentStore) + Send + Sync + 'static,
    ) -> EventRegistration {
        self.inner.events.before_close.add(handler)
    }

    /// Port of the `AfterDispose` event: `handler` runs in [`close`](Self::close) once the
    /// store is marked closed, before its request executors are closed.
    pub fn on_after_close(
        &self,
        handler: impl Fn(&DocumentStore) + Send + Sync + 'static,
    ) -> EventRegistration {
        self.inner.events.after_close.add(handler)
    }

    /// Port of the `RequestExecutorCreated` event: `handler` runs each time the store creates
    /// the request executor of a database.
    ///
    /// It also runs for the single-node executor a subscription worker creates for the
    /// sessions of its batches (once per connection), so request events registered here cover
    /// those sessions' requests, as the store's request events do in C#.
    pub fn on_request_executor_created(
        &self,
        handler: impl Fn(&RequestExecutor) + Send + Sync + 'static,
    ) -> EventRegistration {
        self.inner.events.request_executor_created.add(handler)
    }

    /// Port of `RegisterEvents(requestExecutor)` for an executor the store didn't create
    /// through [`request_executor`](Self::request_executor) (a subscription worker's
    /// single-node executor). The request events are registered on each executor by the
    /// [`on_request_executor_created`](Self::on_request_executor_created) handlers, so this
    /// runs them.
    pub(crate) fn register_events(&self, executor: &RequestExecutor) {
        self.inner.events.request_executor_created.invoke(executor);
    }

    /// Port of `Dispose`: runs the before-close handlers, closes the Changes API connections,
    /// marks the store closed, runs the after-close handlers and closes the request
    /// executors. Requests through this store (and its clones) fail afterwards. Calling it
    /// again does nothing.
    pub async fn close(&self) {
        if self.inner.closing.swap(true, Ordering::AcqRel) {
            return;
        }
        self.inner.events.before_close.invoke(self);

        let evictions: Vec<_> = lock(&self.inner.aggressive_cache_changes)
            .drain()
            .map(|(_, evict)| evict)
            .collect();
        for evict in evictions {
            evict.close().await;
        }
        let changes: Vec<_> = lock(&self.inner.database_changes)
            .drain()
            .map(|(_, changes)| changes)
            .collect();
        // Each close waits up to 3 seconds for its connection to stop (C# waits 3 seconds
        // for all of them; this is for a graceful shutdown only).
        futures_util::future::join_all(changes.iter().map(DatabaseChanges::close)).await;

        // Port of AsyncMultiDatabaseHiLoIdGenerator.ReturnUnusedRange: return unused HiLo
        // ranges while the executors still work; failures are ignored (the server may be down).
        if let Some(generator) = &self.inner.hilo_id_generator {
            let _ = generator.return_unused_range().await;
        }

        // Port of Subscriptions.Dispose: close the workers, waiting up to 3 seconds.
        self.inner.subscriptions.close_all().await;

        self.inner.disposed.store(true, Ordering::Release);
        self.inner.events.after_close.invoke(self);

        let executors: Vec<_> = lock(&self.inner.request_executors)
            .drain()
            .map(|(_, executor)| executor)
            .collect();
        for executor in executors {
            executor.close();
        }
        if let Some(executor) = lock(&self.inner.cluster_request_executor).take() {
            executor.close();
        }
        for (_, (_, executor)) in lock(&self.inner.server_node_executors).drain() {
            executor.close();
        }
    }

    /// Whether [`close`](Self::close) was called.
    pub fn is_closed(&self) -> bool {
        self.inner.disposed.load(Ordering::Acquire)
    }

    /// Port of `DocumentStoreExtensions.GetDatabase`.
    pub(crate) fn get_database<'a>(&'a self, database: Option<&'a str>) -> Result<&'a str> {
        database.or(self.inner.database.as_deref()).ok_or_else(|| {
            Error::invalid_operation(
                "Cannot determine database to operate on. Please either specify 'database' directly as an action parameter or set the default database to operate on using 'DocumentStore.Database' property. Did you forget to pass 'database' parameter?",
            )
        })
    }

    /// The store's open subscription workers.
    pub(crate) fn subscription_registry(&self) -> &SubscriptionRegistry {
        &self.inner.subscriptions
    }

    /// The session events registered on the store.
    pub(crate) fn session_events(&self) -> &StoreSessionEvents {
        &self.inner.session_events
    }

    /// Port of `GetLastTransactionIndex`: the highest cluster transaction index a session of
    /// this store saw for the database.
    pub(crate) fn last_transaction_index(&self, database: &str) -> Option<i64> {
        lock(&self.inner.last_transaction_index)
            .get(&database.to_lowercase())
            .copied()
            .filter(|index| *index != 0)
    }

    /// Port of `SetLastTransactionIndex`: keeps the highest index per database.
    pub(crate) fn set_last_transaction_index(&self, database: &str, index: Option<i64>) {
        let Some(index) = index else {
            return;
        };
        let mut indexes = lock(&self.inner.last_transaction_index);
        let entry = indexes.entry(database.to_lowercase()).or_insert(index);
        *entry = (*entry).max(index);
    }

    fn assert_not_disposed(&self) -> Result<()> {
        if self.is_closed() {
            return Err(Error::invalid_operation(
                "The document store has already been disposed and cannot be used",
            ));
        }
        Ok(())
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn initialize_validates_urls() {
        assert!(matches!(
            DocumentStore::builder().initialize(),
            Err(Error::InvalidArgument { message, .. }) if message == "Document store URLs cannot be empty"
        ));
        assert!(matches!(
            DocumentStore::builder().urls(["nope"]).initialize(),
            Err(Error::InvalidOperation { .. })
        ));
        assert!(matches!(
            DocumentStore::builder()
                .urls(["https://a:443", "http://b:8080"])
                .initialize(),
            Err(Error::InvalidOperation { .. })
        ));
    }

    #[tokio::test]
    async fn request_executors_are_per_database_and_case_insensitive() {
        let store = DocumentStore::builder()
            .urls(["http://localhost:8080/"])
            .database("Northwind")
            .initialize()
            .unwrap();
        assert_eq!(store.urls(), ["http://localhost:8080"]);
        assert_eq!(store.identifier(), "http://localhost:8080 (DB: Northwind)");
        let created = Arc::new(AtomicUsize::new(0));
        let counter = created.clone();
        let registration = store.on_request_executor_created(move |_| {
            counter.fetch_add(1, Ordering::SeqCst);
        });
        let a = store.request_executor(None).unwrap();
        let b = store.request_executor(Some("northwind")).unwrap();
        assert!(Arc::ptr_eq(&a, &b));
        let c = store.request_executor(Some("Other")).unwrap();
        assert_eq!(c.database_name(), Some("Other"));
        assert_eq!(created.load(Ordering::SeqCst), 2);
        registration.unregister();
        let clone = store.clone();
        store.close().await;
        assert!(a.is_disposed());
        assert!(clone.is_closed());
        assert!(matches!(
            clone.request_executor(None),
            Err(Error::InvalidOperation { .. })
        ));
    }

    #[tokio::test]
    async fn close_runs_the_events_in_order() {
        let store = DocumentStore::builder()
            .urls(["http://localhost:8080"])
            .database("db")
            .identifier("mine")
            .initialize()
            .unwrap();
        assert_eq!(store.identifier(), "mine");
        let log = Arc::new(Mutex::new(Vec::new()));
        let before = log.clone();
        let _before = store.on_before_close(move |store| {
            // The store still works here.
            assert!(store.request_executor(None).is_ok());
            lock(&before).push("before");
        });
        let after = log.clone();
        let _after = store.on_after_close(move |store| {
            assert!(store.is_closed());
            lock(&after).push("after");
        });
        let removed = store.on_after_close(|_| panic!("unregistered"));
        removed.unregister();
        store.close().await;
        store.close().await;
        assert_eq!(*lock(&log), ["before", "after"]);
    }

    #[test]
    fn request_timeouts_are_restored() {
        let store = DocumentStore::builder()
            .urls(["http://localhost:8080"])
            .database("db")
            .initialize()
            .unwrap();
        let executor = store.request_executor(None).unwrap();
        let original = executor.default_timeout();
        {
            let _guard = store
                .set_request_timeout(Duration::from_secs(5), None)
                .unwrap();
            assert_eq!(executor.default_timeout(), Some(Duration::from_secs(5)));
        }
        assert_eq!(executor.default_timeout(), original);
        assert!(
            store
                .set_request_timeout(Duration::from_secs(10 * 24 * 3600), None)
                .is_err()
        );
    }

    #[test]
    fn operations_need_a_database() {
        let store = DocumentStore::builder()
            .urls(["http://localhost:8080"])
            .initialize()
            .unwrap();
        assert!(matches!(
            store.request_executor(None),
            Err(Error::InvalidOperation { message, .. }) if message.starts_with("Cannot determine database to operate on.")
        ));
    }

    // The public futures must be `Send` so they can run on a multi-threaded runtime.
    #[test]
    fn public_futures_are_send() {
        fn assert_send<T: Send>(_: T) {}
        let store = DocumentStore::builder()
            .urls(["http://localhost:1"])
            .database("db")
            .initialize()
            .unwrap();
        let executor = store.request_executor(None).unwrap();
        let mut get = crate::documents::commands::GetDocumentsCommand::new("users/1");
        assert_send(executor.execute(&mut get, None));
        assert_send(
            executor.update_topology(crate::http::UpdateTopologyParameters::new(
                crate::http::ServerNode::new("http://localhost:1", "db"),
            )),
        );
        assert_send(executor.preferred_node());
        let names = crate::server_wide::operations::GetDatabaseNamesOperation::new(0, 1);
        assert_send(store.maintenance().server().send(&names));
        assert_send(store.maintenance().server().for_node("A"));
        let handle = crate::documents::operations::OperationHandle::new(executor.clone(), 1, None);
        assert_send(handle.wait_for_completion());
        assert_send(handle.kill());
        let changes = store.changes(None).unwrap();
        assert_send(changes.ensure_connected_now());
        assert_send(changes.close());
        // Subscribing starts the connection task, which needs a runtime.
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let _entered = runtime.enter();
        let subscription = changes.for_all_documents().unwrap();
        assert_send(subscription.ensure_subscribed_now());
        fn assert_stream_send<S: futures_util::Stream + Send + Unpin>(_: &S) {}
        assert_stream_send(&subscription);
        assert_send(store.listen_to_changes_and_update_the_cache("db"));
        let stats = crate::documents::operations::GetStatisticsOperation::new();
        assert_send(store.maintenance().send(&stats));
        assert_send(store.close());
    }
}
