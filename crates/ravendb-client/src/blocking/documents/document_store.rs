//! The blocking [`DocumentStore`] and its builder.

use super::AggressiveCacheScope;
use super::bulk_insert::BulkInsertOperation;
use super::changes::{DatabaseChanges, SingleNodeDatabaseChanges};
use super::indexes::{ExecuteIndex, ExecuteIndexes};
use super::operations::{MaintenanceOperationExecutor, OperationExecutor};
use super::session::DocumentSession;
use super::subscriptions::DocumentSubscriptions;
use super::time_series::TimeSeriesOperations;
use crate::blocking::documents::ai::AiOperations;
use crate::blocking::runtime::Runtime;
use crate::documents::bulk_insert::BulkInsertOptions;
use crate::documents::conventions::DocumentConventions;
use crate::documents::indexes::IndexCreationTask;
use crate::documents::session::{
    AfterConversionToDocumentEvent, AfterConversionToEntityEvent, AfterSaveChangesEvent,
    BeforeConversionToDocumentEvent, BeforeConversionToEntityEvent, BeforeDeleteEvent,
    BeforeQueryEvent, BeforeStoreEvent, SessionCreatedEvent, SessionDisposingEvent, SessionOptions,
};
use crate::documents::{EventRegistration, RequestTimeoutGuard};
use crate::exceptions::Result;
use crate::http::{Certificate, RequestExecutor};
use std::future::IntoFuture;
use std::sync::Arc;
use std::time::Duration;

/// The blocking form of [`crate::DocumentStore`]: the entry point to a RavenDB database.
///
/// Create one per application with [`DocumentStore::builder`]; clones are cheap and share
/// the store and its runtime (see the [module docs](crate::blocking)). Its methods block the
/// calling thread and panic inside a Tokio runtime.
///
/// ```no_run
/// use ravendb_client::blocking::DocumentStore;
/// use ravendb_client::server_wide::operations::GetDatabaseNamesOperation;
///
/// # fn main() -> ravendb_client::Result<()> {
/// let store = DocumentStore::builder()
///     .urls(["http://localhost:8080"])
///     .database("Northwind")
///     .initialize()?;
/// let names = store
///     .maintenance()
///     .server()
///     .send(GetDatabaseNamesOperation::new(0, 25))?;
/// store.close();
/// # Ok(()) }
/// ```
///
/// When the last clone (and the last session, executor, worker or stream made from it) is
/// dropped, the store is closed as [`close`](Self::close) does and its runtime stops.
#[derive(Debug, Clone)]
pub struct DocumentStore {
    runtime: Runtime,
}

/// Builds a blocking [`DocumentStore`]; see [`DocumentStore::builder`]. The same settings as
/// [`crate::DocumentStoreBuilder`].
#[derive(Debug, Clone, Default)]
#[must_use]
pub struct DocumentStoreBuilder {
    inner: crate::DocumentStoreBuilder,
}

impl DocumentStoreBuilder {
    /// Same as [`urls`](crate::DocumentStoreBuilder::urls) in the async API: the URLs of the
    /// cluster's nodes (one is enough).
    pub fn urls<I, S>(self, urls: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            inner: self.inner.urls(urls),
        }
    }

    /// Same as [`database`](crate::DocumentStoreBuilder::database) in the async API: the
    /// default database.
    pub fn database(self, database: impl Into<String>) -> Self {
        Self {
            inner: self.inner.database(database),
        }
    }

    /// Same as [`conventions`](crate::DocumentStoreBuilder::conventions) in the async API.
    pub fn conventions(self, conventions: DocumentConventions) -> Self {
        Self {
            inner: self.inner.conventions(conventions),
        }
    }

    /// Same as [`certificate`](crate::DocumentStoreBuilder::certificate) in the async API:
    /// the client certificate for a secured server.
    pub fn certificate(self, certificate: Certificate) -> Self {
        Self {
            inner: self.inner.certificate(certificate),
        }
    }

    /// Same as [`identifier`](crate::DocumentStoreBuilder::identifier) in the async API: a
    /// name for the store in logs.
    pub fn identifier(self, identifier: impl Into<String>) -> Self {
        Self {
            inner: self.inner.identifier(identifier),
        }
    }

    /// Same as [`initialize`](crate::DocumentStoreBuilder::initialize) in the async API
    /// (validates the settings; no requests are sent yet), and starts the store's runtime.
    pub fn initialize(self) -> Result<DocumentStore> {
        let store = self.inner.initialize()?;
        Ok(DocumentStore {
            runtime: Runtime::new(store)?,
        })
    }
}

impl From<crate::DocumentStoreBuilder> for DocumentStoreBuilder {
    /// A blocking builder with the async builder's settings, for code that receives one (a
    /// test harness, a configuration helper).
    fn from(inner: crate::DocumentStoreBuilder) -> Self {
        Self { inner }
    }
}

impl DocumentStore {
    pub(crate) fn from_runtime(runtime: Runtime) -> Self {
        Self { runtime }
    }

    pub(crate) fn runtime(&self) -> &Runtime {
        &self.runtime
    }

    /// A builder for a store.
    pub fn builder() -> DocumentStoreBuilder {
        DocumentStoreBuilder::default()
    }

    /// The async store this one wraps. Its futures can run on this store's runtime with
    /// [`block_on`](Self::block_on), for the parts of the API that have no blocking form.
    pub fn as_async(&self) -> &crate::DocumentStore {
        self.runtime.store()
    }

    /// Runs a future of the async API to completion on this store's runtime, blocking the
    /// calling thread: the escape hatch for the parts of the async API that have no blocking
    /// form, such as the smuggler.
    ///
    /// ```no_run
    /// use ravendb_client::documents::smuggler::DatabaseSmugglerExportOptions;
    ///
    /// # fn demo(store: ravendb_client::blocking::DocumentStore) -> ravendb_client::Result<()> {
    /// let smuggler = store.as_async().smuggler();
    /// let options = DatabaseSmugglerExportOptions::new();
    /// let export = store.block_on(smuggler.export(&options, "northwind.ravendbdump"))?;
    /// store.block_on(export.wait_for_completion())?;
    /// # Ok(()) }
    /// ```
    ///
    /// Panics inside a Tokio runtime, like every blocking call.
    #[track_caller]
    pub fn block_on<F: IntoFuture>(&self, future: F) -> F::Output {
        self.runtime.block_on(future)
    }

    /// Same as [`urls`](crate::DocumentStore::urls) in the async API.
    pub fn urls(&self) -> &[String] {
        self.as_async().urls()
    }

    /// Same as [`database`](crate::DocumentStore::database) in the async API: the default
    /// database.
    pub fn database(&self) -> Option<&str> {
        self.as_async().database()
    }

    /// Same as [`conventions`](crate::DocumentStore::conventions) in the async API.
    pub fn conventions(&self) -> &DocumentConventions {
        self.as_async().conventions()
    }

    /// Same as [`certificate`](crate::DocumentStore::certificate) in the async API.
    pub fn certificate(&self) -> Option<&Certificate> {
        self.as_async().certificate()
    }

    /// Same as [`identifier`](crate::DocumentStore::identifier) in the async API.
    pub fn identifier(&self) -> String {
        self.as_async().identifier()
    }

    /// Same as [`request_executor`](crate::DocumentStore::request_executor) in the async API.
    /// The executor is the async one: run its commands with [`block_on`](Self::block_on).
    pub fn request_executor(&self, database: Option<&str>) -> Result<Arc<RequestExecutor>> {
        self.runtime
            .entered(|| self.as_async().request_executor(database))
    }

    /// Same as [`changes`](crate::DocumentStore::changes) in the async API: the Changes API
    /// of `database` (the default database when `None`).
    pub fn changes(&self, database: Option<&str>) -> Result<DatabaseChanges> {
        let changes = self.runtime.entered(|| self.as_async().changes(database))?;
        Ok(DatabaseChanges::new(changes, self.runtime.clone()))
    }

    /// Same as [`changes_for_node`](crate::DocumentStore::changes_for_node) in the async API.
    pub fn changes_for_node(
        &self,
        database: Option<&str>,
        node_tag: &str,
    ) -> Result<SingleNodeDatabaseChanges> {
        let changes = self
            .runtime
            .entered(|| self.as_async().changes_for_node(database, node_tag))?;
        Ok(SingleNodeDatabaseChanges::new(
            changes,
            self.runtime.clone(),
        ))
    }

    /// Same as [`operations`](crate::DocumentStore::operations) in the async API: sends
    /// operations to the default database.
    pub fn operations(&self) -> OperationExecutor {
        OperationExecutor::new(self.as_async().operations(), self.runtime.clone())
    }

    /// Same as [`maintenance`](crate::DocumentStore::maintenance) in the async API: sends
    /// maintenance operations, and server operations through
    /// [`server`](MaintenanceOperationExecutor::server).
    pub fn maintenance(&self) -> MaintenanceOperationExecutor {
        MaintenanceOperationExecutor::new(self.as_async().maintenance(), self.runtime.clone())
    }

    /// Same as [`set_request_timeout`](crate::DocumentStore::set_request_timeout) in the
    /// async API: the timeout applies until the guard is dropped.
    pub fn set_request_timeout(
        &self,
        timeout: Duration,
        database: Option<&str>,
    ) -> Result<RequestTimeoutGuard> {
        self.runtime
            .entered(|| self.as_async().set_request_timeout(timeout, database))
    }

    /// Same as [`on_before_close`](crate::DocumentStore::on_before_close) in the async API.
    /// The handler gets the async store and runs inside the runtime: it must not call the
    /// blocking API.
    pub fn on_before_close(
        &self,
        handler: impl Fn(&crate::DocumentStore) + Send + Sync + 'static,
    ) -> EventRegistration {
        self.as_async().on_before_close(handler)
    }

    /// Same as [`on_after_close`](crate::DocumentStore::on_after_close) in the async API.
    /// The handler gets the async store and runs inside the runtime: it must not call the
    /// blocking API.
    pub fn on_after_close(
        &self,
        handler: impl Fn(&crate::DocumentStore) + Send + Sync + 'static,
    ) -> EventRegistration {
        self.as_async().on_after_close(handler)
    }

    /// Same as [`on_request_executor_created`](crate::DocumentStore::on_request_executor_created)
    /// in the async API.
    pub fn on_request_executor_created(
        &self,
        handler: impl Fn(&RequestExecutor) + Send + Sync + 'static,
    ) -> EventRegistration {
        self.as_async().on_request_executor_created(handler)
    }

    /// Same as [`close`](crate::DocumentStore::close) in the async API: closes the Changes
    /// API connections and the subscription workers, returns unused HiLo ranges and makes
    /// later requests fail. Dropping the last handle does the same.
    pub fn close(&self) {
        self.runtime.block_on(self.as_async().close());
    }

    /// Same as [`is_closed`](crate::DocumentStore::is_closed) in the async API.
    pub fn is_closed(&self) -> bool {
        self.as_async().is_closed()
    }

    /// Same as [`open_session`](crate::DocumentStore::open_session) in the async API: a
    /// session on the default database.
    pub fn open_session(&self) -> Result<DocumentSession> {
        self.open_session_with(SessionOptions::new())
    }

    /// Same as [`open_session_with`](crate::DocumentStore::open_session_with) in the async
    /// API.
    pub fn open_session_with(&self, options: SessionOptions) -> Result<DocumentSession> {
        let session = self
            .runtime
            .entered(|| self.as_async().open_session_with(options))?;
        Ok(DocumentSession::new(session, self.runtime.clone()))
    }

    /// Same as [`bulk_insert`](crate::DocumentStore::bulk_insert) in the async API: a bulk
    /// insert into the default database.
    pub fn bulk_insert(&self) -> Result<BulkInsertOperation> {
        self.bulk_insert_with(None, BulkInsertOptions::new())
    }

    /// Same as [`bulk_insert_with`](crate::DocumentStore::bulk_insert_with) in the async API.
    pub fn bulk_insert_with(
        &self,
        database: Option<&str>,
        options: BulkInsertOptions,
    ) -> Result<BulkInsertOperation> {
        let operation = self
            .runtime
            .entered(|| self.as_async().bulk_insert_with(database, options))?;
        Ok(BulkInsertOperation::new(operation, self.runtime.clone()))
    }

    /// Same as [`subscriptions`](crate::DocumentStore::subscriptions) in the async API.
    pub fn subscriptions(&self) -> DocumentSubscriptions {
        DocumentSubscriptions::new(self.as_async().subscriptions(), self.runtime.clone())
    }

    /// Same as [`execute_index`](crate::DocumentStore::execute_index) in the async API:
    /// deploys one index; finish it with `wait()`.
    pub fn execute_index<'a>(&'a self, task: &'a dyn IndexCreationTask) -> ExecuteIndex<'a> {
        ExecuteIndex::new(self.as_async().execute_index(task), &self.runtime)
    }

    /// Same as [`execute_indexes`](crate::DocumentStore::execute_indexes) in the async API:
    /// deploys several indexes in one request; finish it with `wait()`.
    pub fn execute_indexes<'a>(
        &'a self,
        tasks: &'a [&'a dyn IndexCreationTask],
    ) -> ExecuteIndexes<'a> {
        ExecuteIndexes::new(self.as_async().execute_indexes(tasks), &self.runtime)
    }

    /// Same as [`aggressively_cache_for`](crate::DocumentStore::aggressively_cache_for) in the
    /// async API: finish it with `wait()` for a guard that keeps aggressive caching on until
    /// it is dropped.
    pub fn aggressively_cache_for(&self, duration: Duration) -> AggressiveCacheScope<'_> {
        AggressiveCacheScope::new(
            self.as_async().aggressively_cache_for(duration),
            &self.runtime,
        )
    }

    /// Same as [`aggressively_cache`](crate::DocumentStore::aggressively_cache) in the async
    /// API.
    pub fn aggressively_cache(&self) -> AggressiveCacheScope<'_> {
        AggressiveCacheScope::new(self.as_async().aggressively_cache(), &self.runtime)
    }

    /// Same as [`disable_aggressive_caching`](crate::DocumentStore::disable_aggressive_caching)
    /// in the async API.
    pub fn disable_aggressive_caching(&self) -> AggressiveCacheScope<'_> {
        AggressiveCacheScope::new(self.as_async().disable_aggressive_caching(), &self.runtime)
    }

    /// Same as [`time_series`](crate::DocumentStore::time_series) in the async API: registers
    /// value names and sets rollup and retention policies.
    pub fn time_series(&self) -> TimeSeriesOperations {
        TimeSeriesOperations::new(self.as_async().time_series(), self.runtime.clone())
    }

    /// Same as [`ai`](crate::DocumentStore::ai) in the async API (RavenDB 7.2): creates,
    /// reads and deletes the AI agents of the store's database, and holds conversations
    /// with them.
    pub fn ai(&self) -> AiOperations {
        AiOperations::new(self.as_async().ai(), self.runtime.clone())
    }
}

/// Session events registered on the store (they apply to the sessions opened afterwards).
/// The handlers get the async types and run inside the blocking call that triggers them, so
/// they must not call the blocking API.
impl DocumentStore {
    /// Same as [`on_before_store`](crate::DocumentStore::on_before_store) in the async API.
    pub fn on_before_store(
        &self,
        handler: impl Fn(&mut BeforeStoreEvent<'_>) + Send + Sync + 'static,
    ) -> EventRegistration {
        self.as_async().on_before_store(handler)
    }

    /// Same as [`on_after_save_changes`](crate::DocumentStore::on_after_save_changes) in the
    /// async API.
    pub fn on_after_save_changes(
        &self,
        handler: impl Fn(&AfterSaveChangesEvent<'_>) + Send + Sync + 'static,
    ) -> EventRegistration {
        self.as_async().on_after_save_changes(handler)
    }

    /// Same as [`on_before_delete`](crate::DocumentStore::on_before_delete) in the async API.
    pub fn on_before_delete(
        &self,
        handler: impl Fn(&BeforeDeleteEvent<'_>) + Send + Sync + 'static,
    ) -> EventRegistration {
        self.as_async().on_before_delete(handler)
    }

    /// Same as [`on_before_query`](crate::DocumentStore::on_before_query) in the async API.
    pub fn on_before_query(
        &self,
        handler: impl Fn(&mut BeforeQueryEvent<'_, '_>) + Send + Sync + 'static,
    ) -> EventRegistration {
        self.as_async().on_before_query(handler)
    }

    /// Same as
    /// [`on_before_conversion_to_document`](crate::DocumentStore::on_before_conversion_to_document)
    /// in the async API.
    pub fn on_before_conversion_to_document(
        &self,
        handler: impl Fn(&BeforeConversionToDocumentEvent<'_>) + Send + Sync + 'static,
    ) -> EventRegistration {
        self.as_async().on_before_conversion_to_document(handler)
    }

    /// Same as
    /// [`on_after_conversion_to_document`](crate::DocumentStore::on_after_conversion_to_document)
    /// in the async API.
    pub fn on_after_conversion_to_document(
        &self,
        handler: impl Fn(&mut AfterConversionToDocumentEvent<'_>) + Send + Sync + 'static,
    ) -> EventRegistration {
        self.as_async().on_after_conversion_to_document(handler)
    }

    /// Same as
    /// [`on_before_conversion_to_entity`](crate::DocumentStore::on_before_conversion_to_entity)
    /// in the async API.
    pub fn on_before_conversion_to_entity(
        &self,
        handler: impl Fn(&mut BeforeConversionToEntityEvent<'_>) + Send + Sync + 'static,
    ) -> EventRegistration {
        self.as_async().on_before_conversion_to_entity(handler)
    }

    /// Same as
    /// [`on_after_conversion_to_entity`](crate::DocumentStore::on_after_conversion_to_entity)
    /// in the async API.
    pub fn on_after_conversion_to_entity(
        &self,
        handler: impl Fn(&mut AfterConversionToEntityEvent<'_>) + Send + Sync + 'static,
    ) -> EventRegistration {
        self.as_async().on_after_conversion_to_entity(handler)
    }

    /// Same as [`on_session_created`](crate::DocumentStore::on_session_created) in the async
    /// API. The event holds the async session.
    pub fn on_session_created(
        &self,
        handler: impl Fn(&mut SessionCreatedEvent<'_>) + Send + Sync + 'static,
    ) -> EventRegistration {
        self.as_async().on_session_created(handler)
    }

    /// Same as [`on_session_disposing`](crate::DocumentStore::on_session_disposing) in the
    /// async API. The event holds the async session.
    pub fn on_session_disposing(
        &self,
        handler: impl Fn(&SessionDisposingEvent<'_>) + Send + Sync + 'static,
    ) -> EventRegistration {
        self.as_async().on_session_disposing(handler)
    }
}
