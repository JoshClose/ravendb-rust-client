//! Port of `Raven.Client/Documents/DocumentStore.cs` and `DocumentStoreBase.cs` (with
//! `Extensions/DocumentStoreExtensions.GetDatabase`).
//!
//! Phase 1 has initialization, request executors per database, the operation executors, the
//! HiLo id generator and `close`. Sessions (Phase 2), changes, subscriptions, bulk insert and
//! aggressive caching come later.

use crate::documents::conventions::DocumentConventions;
use crate::documents::identity::MultiDatabaseHiLoIdGenerator;
use crate::documents::operations::{MaintenanceOperationExecutor, OperationExecutor};
use crate::exceptions::{Error, Result};
use crate::http::request_executor::validate_urls;
use crate::http::{Certificate, ClusterRequestExecutor, RequestExecutor};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};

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
    disposed: AtomicBool,
    /// Port of `_asyncMultiDbHiLo`: `None` when the conventions brought their own id
    /// generator.
    hilo_id_generator: Option<Arc<MultiDatabaseHiLoIdGenerator>>,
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

    /// Port of `Initialize`: validates the settings and creates the store. No requests are
    /// sent until the store is used.
    pub fn initialize(self) -> Result<DocumentStore> {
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
                    disposed: AtomicBool::new(false),
                    hilo_id_generator,
                }
            }),
        })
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
        executors.insert(key, executor.clone());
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

    /// Port of `Operations`: sends operations to the default database.
    pub fn operations(&self) -> OperationExecutor {
        OperationExecutor::new(self.clone(), None)
    }

    /// Port of `Maintenance`: sends maintenance operations to the default database, and
    /// server operations through [`server`](MaintenanceOperationExecutor::server).
    pub fn maintenance(&self) -> MaintenanceOperationExecutor {
        MaintenanceOperationExecutor::new(self.clone(), None)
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

    /// Port of `Dispose`: returns the unused HiLo ranges and closes the request executors.
    /// Requests through this store (and its clones) fail afterwards.
    pub async fn close(&self) {
        if self.is_closed() {
            return;
        }
        // Return unused HiLo ranges while the executors still work; failures are ignored
        // (the server may be down).
        if let Some(generator) = &self.inner.hilo_id_generator {
            let _ = generator.return_unused_range().await;
        }
        if self.inner.disposed.swap(true, Ordering::AcqRel) {
            return;
        }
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
        let a = store.request_executor(None).unwrap();
        let b = store.request_executor(Some("northwind")).unwrap();
        assert!(Arc::ptr_eq(&a, &b));
        let c = store.request_executor(Some("Other")).unwrap();
        assert_eq!(c.database_name(), Some("Other"));
        let clone = store.clone();
        store.close().await;
        assert!(a.is_disposed());
        assert!(clone.is_closed());
        assert!(matches!(
            clone.request_executor(None),
            Err(Error::InvalidOperation { .. })
        ));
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
        assert_send(store.close());
    }
}
