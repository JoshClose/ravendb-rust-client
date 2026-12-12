//! [`TestDriver`]: a port of `Raven.TestDriver/RavenTestDriver.cs` and
//! `GetDocumentStoreOptions.cs`.
//!
//! C# users derive their test class from `RavenTestDriver` and override `PreInitialize`,
//! `PreConfigureDatabase` and `SetupDatabase`. Here the same hooks are closures registered on
//! a [`TestDriver`], which tests build in a shared helper and ask for document stores.

use crate::database::TestDatabase;
use crate::error::{Error, HookError, Result};
use crate::server::{TestServer, unique_database_name};
use ravendb_client::documents::commands::{DeleteDocumentCommand, HeadDocumentCommand};
use ravendb_client::documents::conventions::{DocumentConventions, DocumentConventionsBuilder};
use ravendb_client::documents::indexes::{IndexErrors, IndexState};
use ravendb_client::documents::operations::GetStatisticsOperation;
use ravendb_client::documents::operations::indexes::GetIndexErrorsOperation;
use ravendb_client::documents::smuggler::DatabaseSmugglerImportOptions;
use ravendb_client::server_wide::DatabaseRecord;
use ravendb_client::{DocumentStore, DocumentStoreBuilder, RavenCommand};
use std::fmt;
use std::future::Future;
use std::io::IsTerminal;
use std::ops::Deref;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long [`wait_for_indexing`] waits by default (C#: one minute).
pub const DEFAULT_WAIT_FOR_INDEXING_TIMEOUT: Duration = Duration::from_secs(60);

type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + Send>>;
type StoreHook = Arc<dyn Fn(DocumentStoreBuilder) -> DocumentStoreBuilder + Send + Sync>;
type ConventionsHook =
    Arc<dyn Fn(DocumentConventionsBuilder) -> DocumentConventionsBuilder + Send + Sync>;
type RecordHook = Arc<dyn Fn(&mut DatabaseRecord) + Send + Sync>;
type SetupHook =
    Arc<dyn Fn(DocumentStore) -> BoxFuture<std::result::Result<(), HookError>> + Send + Sync>;

/// Port of `GetDocumentStoreOptions`: per-call options for
/// [`TestDriver::document_store_with`].
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct DocumentStoreOptions {
    wait_for_indexing_timeout: Option<Duration>,
}

impl DocumentStoreOptions {
    /// Options with nothing set.
    pub fn new() -> Self {
        Self::default()
    }

    /// Port of `WaitForIndexingTimeout`: after the setup hook ran, wait up to `timeout` until
    /// the new database's indexes are not stale (see [`wait_for_indexing`]).
    pub fn wait_for_indexing_timeout(mut self, timeout: Duration) -> Self {
        self.wait_for_indexing_timeout = Some(timeout);
        self
    }
}

/// Port of `RavenTestDriver`: gives each test a document store with a database of its own,
/// prepared by the hooks registered on the driver.
///
/// C# tests derive from `RavenTestDriver` and override its virtual methods. In Rust, build a
/// driver with the hooks in a helper that every test calls, and ask it for stores:
///
/// | C# | Rust |
/// |---|---|
/// | `ConfigureServer(TestServerOptions)` | [`configure_server`](crate::configure_server) |
/// | `GetDocumentStore([CallerMemberName] database)` | [`document_store`](Self::document_store), with the name from [`database_prefix`](Self::database_prefix) |
/// | `GetDocumentStore(GetDocumentStoreOptions)` | [`document_store_with`](Self::document_store_with) |
/// | `PreInitialize(IDocumentStore)` | [`pre_initialize`](Self::pre_initialize), [`conventions`](Self::conventions) |
/// | `PreConfigureDatabase(DatabaseRecord)` | [`pre_configure_database`](Self::pre_configure_database) |
/// | `SetupDatabase(IDocumentStore)` | [`setup_database`](Self::setup_database) |
/// | `DatabaseDumpFilePath` | [`import_dump`](Self::import_dump) |
/// | `WaitForIndexing(store, database, timeout)` | [`wait_for_indexing`], [`TestDocumentStore::wait_for_indexing`] |
/// | `WaitForUserToContinueTheTest(store)` | [`TestDocumentStore::wait_for_user_to_continue_the_test`] |
/// | `Dispose()` (deletes the databases) | dropping the [`TestDocumentStore`], or [`TestDocumentStore::close`] |
///
/// ```no_run
/// use ravendb_test_driver::{DocumentStoreOptions, TestDriver};
/// use std::time::Duration;
///
/// fn driver() -> TestDriver {
///     TestDriver::new()
///         .database_prefix("orders")
///         .conventions(|c| c.max_number_of_requests_per_session(50))
///         .setup_database(|store| async move {
///             // Create indexes, seed documents, ...
///             let _ = store;
///             Ok(())
///         })
/// }
///
/// #[tokio::test]
/// #[ignore = "requires a RavenDB server"]
/// async fn finds_orders() -> Result<(), Box<dyn std::error::Error>> {
///     let store = driver()
///         .document_store_with(
///             DocumentStoreOptions::new().wait_for_indexing_timeout(Duration::from_secs(30)),
///         )
///         .await?;
///     // `store` derefs to a ravendb_client::DocumentStore for the new database.
///     // ...
///     store.close().await?; // optional: dropping it also deletes the database
///     Ok(())
/// }
/// # fn main() {}
/// ```
///
/// A driver is cheap to clone: clones share the hooks. Every store it hands out gets a new
/// database, so tests using the same driver can run in parallel.
#[derive(Clone, Default)]
pub struct TestDriver {
    server: Option<TestServer>,
    database_prefix: Option<String>,
    pre_initialize: Option<StoreHook>,
    conventions: Option<ConventionsHook>,
    pre_configure_database: Option<RecordHook>,
    setup_database: Option<SetupHook>,
    dump: Option<PathBuf>,
}

impl fmt::Debug for TestDriver {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TestDriver")
            .field("server", &self.server.as_ref().map(TestServer::url))
            .field("database_prefix", &self.database_prefix)
            .field("pre_initialize", &self.pre_initialize.is_some())
            .field("conventions", &self.conventions.is_some())
            .field(
                "pre_configure_database",
                &self.pre_configure_database.is_some(),
            )
            .field("setup_database", &self.setup_database.is_some())
            .field("dump", &self.dump)
            .finish()
    }
}

impl TestDriver {
    /// A driver for the per-process shared server ([`TestServer::shared`]), with no hooks.
    pub fn new() -> Self {
        Self::default()
    }

    /// Uses `server` instead of the shared server (C#'s internal `ConfigureScopedServer`).
    pub fn server(mut self, server: TestServer) -> Self {
        self.server = Some(server);
        self
    }

    /// The start of every database name, followed by `_` and a unique suffix (default
    /// `test`). C# names databases after the calling test method, which Rust can't see; pass
    /// the test's or the module's name to find its databases in the Studio.
    pub fn database_prefix(mut self, prefix: impl Into<String>) -> Self {
        self.database_prefix = Some(prefix.into());
        self
    }

    /// Port of `PreInitialize`: changes the store builder (with the URLs, the database and the
    /// conventions already set) before the store is initialized.
    pub fn pre_initialize(
        mut self,
        hook: impl Fn(DocumentStoreBuilder) -> DocumentStoreBuilder + Send + Sync + 'static,
    ) -> Self {
        self.pre_initialize = Some(Arc::new(hook));
        self
    }

    /// Changes the conventions of the stores, the usual reason for C#'s `PreInitialize`. The
    /// builder starts from the defaults with `disable_topology_cache` set, as C#'s test driver
    /// sets `DisableTopologyCache`.
    pub fn conventions(
        mut self,
        hook: impl Fn(DocumentConventionsBuilder) -> DocumentConventionsBuilder + Send + Sync + 'static,
    ) -> Self {
        self.conventions = Some(Arc::new(hook));
        self
    }

    /// Port of `PreConfigureDatabase`: changes the record each database is created from.
    /// Keep the database name: the driver chose it to be unique.
    pub fn pre_configure_database(
        mut self,
        hook: impl Fn(&mut DatabaseRecord) + Send + Sync + 'static,
    ) -> Self {
        self.pre_configure_database = Some(Arc::new(hook));
        self
    }

    /// Port of `SetupDatabase`: runs after the store is initialized (and after the dump of
    /// [`import_dump`](Self::import_dump) was imported), with a clone of the new store, for
    /// creating indexes or seeding documents. An error fails the
    /// [`document_store`](Self::document_store) call with [`Error::Setup`].
    ///
    /// ```no_run
    /// # use ravendb_test_driver::TestDriver;
    /// use ravendb_client::documents::commands::PutDocumentCommand;
    /// use serde_json::json;
    ///
    /// let driver = TestDriver::new().setup_database(|store| async move {
    ///     let user = json!({ "Name": "John", "@metadata": { "@collection": "Users" } });
    ///     let mut put = PutDocumentCommand::new("users/1", None, &user)?;
    ///     store.request_executor(None)?.execute(&mut put, None).await?;
    ///     Ok(())
    /// });
    /// ```
    pub fn setup_database<F, Fut>(mut self, hook: F) -> Self
    where
        F: Fn(DocumentStore) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = std::result::Result<(), HookError>> + Send + 'static,
    {
        self.setup_database = Some(Arc::new(move |store| Box::pin(hook(store))));
        self
    }

    /// Port of `DatabaseDumpFilePath`: imports this `.ravendbdump` file into every new
    /// database before the setup hook runs.
    pub fn import_dump(mut self, path: impl Into<PathBuf>) -> Self {
        self.dump = Some(path.into());
        self
    }

    /// Port of `GetDocumentStore()`: creates a database with a unique name, runs the hooks
    /// and returns an initialized store whose default database is the new one.
    pub async fn document_store(&self) -> Result<TestDocumentStore> {
        self.document_store_with(DocumentStoreOptions::default())
            .await
    }

    /// Port of `GetDocumentStore(GetDocumentStoreOptions)`: like
    /// [`document_store`](Self::document_store), then waits for indexing if the options ask
    /// for it.
    ///
    /// The steps, as in C#: create the database from the record (after
    /// [`pre_configure_database`](Self::pre_configure_database)); build the store with the
    /// [`conventions`](Self::conventions) and [`pre_initialize`](Self::pre_initialize) hooks
    /// and initialize it; import the [dump](Self::import_dump); run the
    /// [setup](Self::setup_database) hook; wait for indexing. If a step fails, the database is
    /// deleted again.
    pub async fn document_store_with(
        &self,
        options: DocumentStoreOptions,
    ) -> Result<TestDocumentStore> {
        let server = match &self.server {
            Some(server) => server.clone(),
            None => TestServer::shared().await?,
        };
        let prefix = self.database_prefix.as_deref().unwrap_or("test");
        let mut record = DatabaseRecord::new(unique_database_name(prefix));
        if let Some(hook) = &self.pre_configure_database {
            hook(&mut record);
        }
        let database = server.create_database_from_record(&record).await?;
        // On error, dropping `database` deletes it again.
        let store = self.prepare(&database, &options).await?;
        Ok(TestDocumentStore { store, database })
    }

    async fn prepare(
        &self,
        database: &TestDatabase,
        options: &DocumentStoreOptions,
    ) -> Result<DocumentStore> {
        let mut conventions = DocumentConventions::builder().disable_topology_cache(true);
        if let Some(hook) = &self.conventions {
            conventions = hook(conventions);
        }
        let mut builder = database.store_builder()?.conventions(conventions.build()?);
        if let Some(hook) = &self.pre_initialize {
            builder = hook(builder);
        }
        let store = builder.initialize()?;
        let result = async {
            if let Some(dump) = &self.dump {
                let import = store
                    .smuggler()
                    .for_database(database.name())
                    .import(&DatabaseSmugglerImportOptions::new(), dump)
                    .await?;
                import.wait_for_completion().await?;
            }
            if let Some(hook) = &self.setup_database {
                hook(store.clone()).await.map_err(Error::Setup)?;
            }
            if let Some(timeout) = options.wait_for_indexing_timeout {
                wait_for_indexing(&store, Some(database.name()), Some(timeout)).await?;
            }
            Ok(())
        }
        .await;
        match result {
            Ok(()) => Ok(store),
            Err(e) => {
                store.close().await;
                Err(e)
            }
        }
    }
}

/// A document store for a database that exists for one test, from
/// [`TestDriver::document_store`]. It derefs to the `ravendb_client::DocumentStore`, whose
/// default database is the test's database.
///
/// Dropping it deletes the database (best effort, even while a failed assertion unwinds),
/// like C#'s store `AfterDispose` handler. [`close`](Self::close) closes the store and
/// deletes the database, reporting errors.
pub struct TestDocumentStore {
    store: DocumentStore,
    database: TestDatabase,
}

impl fmt::Debug for TestDocumentStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TestDocumentStore")
            .field("database", &self.database.name())
            .field("urls", &self.store.urls())
            .finish()
    }
}

impl Deref for TestDocumentStore {
    type Target = DocumentStore;

    fn deref(&self) -> &DocumentStore {
        &self.store
    }
}

impl TestDocumentStore {
    /// The store.
    pub fn store(&self) -> &DocumentStore {
        &self.store
    }

    /// The test's database (named `test_database` so it doesn't hide the store's own
    /// `database()`, the default database name).
    pub fn test_database(&self) -> &TestDatabase {
        &self.database
    }

    /// The name of the test's database.
    pub fn database_name(&self) -> &str {
        self.database.name()
    }

    /// Waits until the database's indexes are not stale; see [`wait_for_indexing`]. `None`
    /// waits up to [`DEFAULT_WAIT_FOR_INDEXING_TIMEOUT`].
    pub async fn wait_for_indexing(&self, timeout: Option<Duration>) -> Result<()> {
        wait_for_indexing(&self.store, Some(self.database.name()), timeout).await
    }

    /// Port of `WaitForUserToContinueTheTest`: prints the database's page in the Studio, opens
    /// it in a browser and waits until a document with the id `Debug/Done` exists (create it in
    /// the Studio to continue), then deletes that document.
    ///
    /// C# only waits while a debugger is attached. This waits only when standard error is a
    /// terminal, so a call left in a test never blocks a CI run.
    pub async fn wait_for_user_to_continue_the_test(&self) -> Result<()> {
        if !std::io::stderr().is_terminal() {
            return Ok(());
        }
        let url = studio_documents_url(&self.store.urls()[0], self.database.name());
        eprintln!("ravendb-test-driver: waiting for the document Debug/Done; see {url}");
        open_browser(&url);
        let executor = self.store.request_executor(None)?;
        loop {
            tokio::time::sleep(Duration::from_millis(500)).await;
            let mut head = HeadDocumentCommand::new("Debug/Done", None);
            executor.execute(&mut head, None).await?;
            if head.into_result().is_some() {
                let mut delete = DeleteDocumentCommand::new("Debug/Done", None);
                executor.execute(&mut delete, None).await?;
                return Ok(());
            }
        }
    }

    /// Closes the store, then hard-deletes the database and waits until it is gone.
    pub async fn close(self) -> Result<()> {
        let Self { store, database } = self;
        store.close().await;
        database.delete().await
    }
}

/// Port of `RavenTestDriver.WaitForIndexing`: waits until every index of the database that
/// isn't disabled is not stale (and no side-by-side replacement index is left), polling the
/// database statistics every 100 ms. `database` defaults to the store's; `timeout` to
/// [`DEFAULT_WAIT_FOR_INDEXING_TIMEOUT`].
///
/// Fails with [`Error::Timeout`] when the time runs out, or as soon as an index is in the
/// error state; the message lists the indexing errors.
pub async fn wait_for_indexing(
    store: &DocumentStore,
    database: Option<&str>,
    timeout: Option<Duration>,
) -> Result<()> {
    let maintenance = match database {
        Some(database) => store.maintenance().for_database(database),
        None => store.maintenance(),
    };
    let timeout = timeout.unwrap_or(DEFAULT_WAIT_FOR_INDEXING_TIMEOUT);
    let started = Instant::now();
    while started.elapsed() < timeout {
        let statistics = maintenance.send(GetStatisticsOperation::new()).await?;
        let side_by_side =
            ravendb_client::constants::documents::indexing::SIDE_BY_SIDE_INDEX_NAME_PREFIX;
        if statistics
            .indexes
            .iter()
            .filter(|index| index.state != IndexState::Disabled)
            .all(|index| !index.is_stale && !index.name.starts_with(side_by_side))
        {
            return Ok(());
        }
        if statistics
            .indexes
            .iter()
            .any(|index| index.state == IndexState::Error)
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let errors = maintenance.send(GetIndexErrorsOperation::new()).await?;
    Err(Error::Timeout(stale_message(timeout, &errors)))
}

/// C#'s message: the timeout, then each index's errors.
fn stale_message(timeout: Duration, errors: &[IndexErrors]) -> String {
    let mut message = format!("The indexes stayed stale for more than {timeout:?}.");
    let with_errors: Vec<_> = errors.iter().filter(|e| !e.errors.is_empty()).collect();
    if !with_errors.is_empty() {
        message.push_str("Indexing errors:");
        for index in with_errors {
            message.push_str(&format!(
                "\r\nIndex '{}' ({} errors):",
                index.name.as_deref().unwrap_or_default(),
                index.errors.len()
            ));
            for error in &index.errors {
                message.push_str(&format!("\r\n- {error}"));
            }
        }
    }
    message
}

/// The Studio's documents page for a database, as C# builds it.
fn studio_documents_url(server_url: &str, database: &str) -> String {
    let encoded: String = url_encode(database);
    format!(
        "{}/studio/index.html#databases/documents?&database={encoded}&withStop=true",
        server_url.trim_end_matches('/')
    )
}

/// `Uri.EscapeDataString`: everything but unreserved characters is percent-encoded.
fn url_encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// Port of `RavenTestDriver.OpenBrowser`: prints the URL and opens it with the platform's
/// opener. Failures are ignored.
fn open_browser(url: &str) {
    println!("{url}");
    let result = if cfg!(windows) {
        std::process::Command::new("cmd")
            .args(["/c", "start", "Stop & look at Studio", url])
            .spawn()
    } else if cfg!(target_os = "macos") {
        std::process::Command::new("open").arg(url).spawn()
    } else {
        std::process::Command::new("xdg-open").arg(url).spawn()
    };
    drop(result);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn studio_url_escapes_the_database_name() {
        assert_eq!(
            studio_documents_url("http://127.0.0.1:8080/", "my db/1"),
            "http://127.0.0.1:8080/studio/index.html#databases/documents?&database=my%20db%2F1&withStop=true"
        );
    }

    #[test]
    fn stale_message_lists_index_errors() {
        let errors: Vec<IndexErrors> = serde_json::from_value(serde_json::json!([
            { "Name": "Clean", "Errors": [] },
            { "Name": "Users/ByName", "Errors": [
                { "Error": "boom", "Timestamp": "2026-12-11T10:00:00.0000000Z",
                  "Document": "users/1", "Action": "Map" }
            ] }
        ]))
        .unwrap();
        let message = stale_message(Duration::from_secs(1), &errors);
        assert_eq!(
            message,
            "The indexes stayed stale for more than 1s.Indexing errors:\r\nIndex 'Users/ByName' (1 errors):\r\n- Error: boom, Document: users/1, Action: Map"
        );
        assert_eq!(
            stale_message(Duration::from_secs(2), &[]),
            "The indexes stayed stale for more than 2s."
        );
    }

    #[test]
    fn options_and_driver_are_built_by_value() {
        let options = DocumentStoreOptions::new().wait_for_indexing_timeout(Duration::from_secs(5));
        assert_eq!(
            options.wait_for_indexing_timeout,
            Some(Duration::from_secs(5))
        );
        let driver = TestDriver::new()
            .database_prefix("orders")
            .pre_configure_database(|record| record.disabled = false)
            .setup_database(|_store| async { Ok(()) });
        let text = format!("{driver:?}");
        assert!(text.contains("orders"), "{text}");
        assert!(text.contains("setup_database: true"), "{text}");
    }
}
