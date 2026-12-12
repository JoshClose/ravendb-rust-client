//! [`TestServer`]: a RavenDB server for tests, shared per process or dedicated.

use crate::database::TestDatabase;
use crate::default_image::DEFAULT_IMAGE;
use crate::docker::{self, Container, ServerSpec};
use crate::error::{Error, Result};
use crate::tls::TlsOptions;
use ravendb_client::server_wide::DatabaseRecord;
use serde::Deserialize;
use std::fmt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::{OnceCell, Semaphore};

/// Use this server instead of starting a container.
pub const URL_ENV: &str = "RAVENDB_TEST_URL";
/// Start this image instead of [`DEFAULT_IMAGE`].
pub const IMAGE_ENV: &str = "RAVENDB_TEST_IMAGE";
/// A RavenDB license (the JSON text) passed through to containers the driver starts.
pub const LICENSE_ENV: &str = "RAVEN_License";
/// A file holding a RavenDB license, read when [`LICENSE_ENV`] is unset. A missing file means
/// no license. This repository's `.cargo/config.toml` points it at `ravendb-license.json` in the
/// workspace root (gitignored).
pub const LICENSE_FILE_ENV: &str = "RAVENDB_TEST_LICENSE_FILE";

pub(crate) const DEFAULT_STARTUP_TIMEOUT: Duration = Duration::from_secs(120);

/// At most this many databases are created at once in a test process: a freshly started
/// server answers `408` ("didn't get an index notification") when dozens of tests create
/// databases at the same moment.
const MAX_CONCURRENT_CREATIONS: usize = 4;
/// How often creating a database is tried when the server answers `408`.
const CREATE_ATTEMPTS: u32 = 4;
/// How long to look for a database the server timed out creating.
const TIMED_OUT_CREATION_GRACE: Duration = Duration::from_secs(5);

static CREATING: Semaphore = Semaphore::const_new(MAX_CONCURRENT_CREATIONS);

/// Where the license of a server the driver starts comes from.
#[derive(Clone)]
enum License {
    /// The license JSON.
    Json(String),
    /// A file holding the license JSON, read when the server starts.
    File(PathBuf),
}

/// How the test server is started: a port of `TestServerOptions`, with the parts of
/// `Raven.Embedded.ServerOptions` that apply to a server in Docker.
///
/// C#'s test driver runs the server through `Raven.Embedded`; this crate starts a Docker
/// container instead, or attaches to a running server. [`TestServerOptions::default`] reads
/// the environment:
///
/// | Option | Default |
/// |---|---|
/// | [`url`](Self::url) | `RAVENDB_TEST_URL`; when set, the driver attaches to that server instead of starting one |
/// | [`image`](Self::image) | `RAVENDB_TEST_IMAGE`, else [`DEFAULT_IMAGE`] |
/// | [`license`](Self::license) | `RAVEN_License`, else the file named by `RAVENDB_TEST_LICENSE_FILE` (a missing file means no license) |
///
/// Pass them to [`configure_server`](crate::configure_server) for the shared server (C#'s
/// `RavenTestDriver.ConfigureServer`), or to [`TestServer::start_with`] for a dedicated one.
///
/// ```no_run
/// use ravendb_test_driver::TestServerOptions;
///
/// # fn main() -> ravendb_test_driver::Result<()> {
/// // Before the first test asks for a database:
/// ravendb_test_driver::configure_server(
///     TestServerOptions::default()
///         .license_file("ravendb-license.json")
///         .setting("Indexing.MapBatchSize", "128"),
/// )?;
/// # Ok(()) }
/// ```
#[derive(Clone)]
pub struct TestServerOptions {
    image: String,
    license: Option<License>,
    url: Option<String>,
    settings: Vec<(String, String)>,
    startup_timeout: Duration,
}

/// The earlier name of [`TestServerOptions`].
pub type ServerOptions = TestServerOptions;

impl Default for TestServerOptions {
    fn default() -> Self {
        Self {
            image: non_empty_env(IMAGE_ENV).unwrap_or_else(|| DEFAULT_IMAGE.to_owned()),
            license: license_from_env().map(License::Json),
            url: non_empty_env(URL_ENV),
            settings: Vec::new(),
            startup_timeout: DEFAULT_STARTUP_TIMEOUT,
        }
    }
}

impl fmt::Debug for TestServerOptions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let license = self.license.as_ref().map(|license| match license {
            License::Json(_) => "<set>".to_owned(),
            License::File(path) => format!("<file {}>", path.display()),
        });
        f.debug_struct("TestServerOptions")
            .field("image", &self.image)
            .field("license", &license)
            .field("url", &self.url)
            .field("settings", &self.settings)
            .field("startup_timeout", &self.startup_timeout)
            .finish()
    }
}

impl TestServerOptions {
    /// The Docker image to start, such as `ravendb/ravendb:7.2.11-ubuntu.24.04-x64`.
    pub fn image(mut self, image: impl Into<String>) -> Self {
        self.image = image.into();
        self
    }

    /// A RavenDB license (its JSON text), passed to the server as `RAVEN_License`. Port of
    /// `ServerOptions.Licensing.License`.
    pub fn license(mut self, license: impl Into<String>) -> Self {
        self.license = Some(License::Json(license.into()));
        self
    }

    /// A file holding the license JSON, read when the server starts; it must exist then.
    /// Port of `ServerOptions.Licensing.LicensePath`.
    pub fn license_file(mut self, path: impl Into<PathBuf>) -> Self {
        self.license = Some(License::File(path.into()));
        self
    }

    /// Starts the server without a license, even if the environment names one.
    pub fn without_license(mut self) -> Self {
        self.license = None;
        self
    }

    /// Attaches to the running server at `url` instead of starting a container. `None`
    /// starts a container even when `RAVENDB_TEST_URL` is set. The image, license and
    /// settings only apply to servers the driver starts.
    pub fn url(mut self, url: Option<&str>) -> Self {
        self.url = url.map(str::to_owned);
        self
    }

    /// A server setting, such as `("Indexing.MapBatchSize", "128")`, with the configuration
    /// key as written in `settings.json`. The driver passes it to the container as the
    /// environment variable `RAVEN_Indexing_MapBatchSize`. This replaces the
    /// `CommandLineArgs` C#'s test driver passes to its embedded server
    /// (`--Indexing.MapBatchSize=128`).
    pub fn setting(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.settings.push((key.into(), value.into()));
        self
    }

    /// How long to wait for the server to answer after its container starts (default 120 s).
    /// Pulling the image is not included. Port of `MaxServerStartupTimeDuration`.
    pub fn startup_timeout(mut self, timeout: Duration) -> Self {
        self.startup_timeout = timeout;
        self
    }

    /// The license JSON, read from the license file if one was given.
    fn resolve_license(&self) -> Result<Option<String>> {
        match &self.license {
            None => Ok(None),
            Some(License::Json(json)) => Ok(Some(json.clone())),
            Some(License::File(path)) => {
                let text = std::fs::read_to_string(path).map_err(|e| {
                    Error::Config(format!(
                        "could not read the license file {}: {e}",
                        path.display()
                    ))
                })?;
                Ok(Some(compact_json(&text)))
            }
        }
    }

    /// The settings as container environment variables.
    fn settings_env(&self) -> Vec<(String, String)> {
        self.settings
            .iter()
            .map(|(key, value)| (setting_env_name(key), value.clone()))
            .collect()
    }
}

/// `Indexing.MapBatchSize` → `RAVEN_Indexing_MapBatchSize`: the server reads configuration
/// keys from environment variables named this way.
fn setting_env_name(key: &str) -> String {
    let key = key.trim().trim_start_matches("--");
    let key = key.strip_prefix("RAVEN_").unwrap_or(key);
    format!("RAVEN_{}", key.replace('.', "_"))
}

/// The options [`configure_server`] set for the shared server.
static CONFIGURED: Mutex<Option<TestServerOptions>> = Mutex::new(None);

/// Port of `RavenTestDriver.ConfigureServer`: the options the per-process shared server
/// ([`TestServer::shared`]) starts with, instead of [`TestServerOptions::default`]. Call it
/// before the first test asks for the shared server, for example from a helper every test
/// calls first. A later call replaces the earlier options.
///
/// Fails with [`Error::Config`] once the shared server has started, as C# does.
pub fn configure_server(options: TestServerOptions) -> Result<()> {
    if SHARED.initialized() {
        return Err(Error::Config(
            "cannot configure the server after it was started: call configure_server before \
             any test asks for the shared server"
                .into(),
        ));
    }
    *CONFIGURED.lock().unwrap_or_else(|e| e.into_inner()) = Some(options);
    Ok(())
}

/// The server's version, from `GET /build/version`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct ServerVersion {
    /// The release, such as `6.2.24`.
    pub full_version: String,
    /// The line, such as `6.2`.
    pub product_version: String,
    /// The build number, such as `62114`.
    pub build_version: i64,
    /// The short commit hash of the build.
    pub commit_hash: String,
}

struct Inner {
    url: String,
    /// The client certificate, for https servers.
    tls: Option<TlsOptions>,
    /// `None` when the server was not started by this crate (`RAVENDB_TEST_URL`, `connect`).
    container: Option<Container>,
}

/// A RavenDB server for tests.
///
/// Get the per-process shared server with [`TestServer::shared`] (what most tests want), attach
/// to a running server with [`TestServer::connect`], or start a dedicated container with
/// [`TestServer::start`]. Then create a fresh database per test with
/// [`create_database`](Self::create_database).
///
/// A `TestServer` is a cheap handle: clones share the server, and a dedicated server's container
/// is removed when the last handle is dropped. Create handles inside each test rather than
/// storing them in statics; each one has its own HTTP connection pool.
#[derive(Clone)]
pub struct TestServer {
    inner: Arc<Inner>,
    http: reqwest::Client,
}

impl fmt::Debug for TestServer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TestServer")
            .field("url", &self.inner.url)
            .field("container", &self.container_name())
            .finish()
    }
}

static SHARED: OnceCell<std::result::Result<Arc<Inner>, String>> = OnceCell::const_new();

impl TestServer {
    /// The server shared by every test in this process.
    ///
    /// On first use it starts the server with the options given to
    /// [`configure_server`](crate::configure_server), else [`TestServerOptions::default`]: it
    /// either attaches to `RAVENDB_TEST_URL`, or starts a container from `RAVENDB_TEST_IMAGE`
    /// (default [`DEFAULT_IMAGE`]) on a free port, and waits until the server answers. The
    /// container is removed shortly after the process exits, even if tests panic (see the
    /// crate documentation). If startup fails, every later call in the process returns the
    /// same error without retrying.
    pub async fn shared() -> Result<TestServer> {
        let inner = SHARED
            .get_or_init(|| async { init_shared().await.map_err(|e| e.to_string()) })
            .await;
        match inner {
            Ok(inner) => Self::from_inner(inner.clone()),
            Err(message) => Err(Error::SharedServer(message.clone())),
        }
    }

    /// Attaches to a running server at `url` and waits until it answers.
    ///
    /// For an `https` URL, the client certificate comes from `RAVENDB_TEST_CLIENT_CERT` and
    /// `RAVENDB_TEST_CA_CERT` (see [`TlsOptions::from_env`]).
    pub async fn connect(url: &str) -> Result<TestServer> {
        let url = normalize_url(url)?;
        let tls = if url.starts_with("https:") {
            Some(TlsOptions::from_env()?.ok_or_else(|| {
                Error::Config(format!(
                    "{url} is a secured server: set {} to a PEM file with the client \
                     certificate and key (and {} to the CA certificate, for generated \
                     certificates)",
                    crate::tls::CLIENT_CERT_ENV,
                    crate::tls::CA_CERT_ENV
                ))
            })?)
        } else {
            None
        };
        Self::attach(url, tls).await
    }

    /// Attaches to a running secured server at `url` with the given client certificate, and
    /// waits until it answers.
    pub async fn connect_with_tls(url: &str, tls: TlsOptions) -> Result<TestServer> {
        Self::attach(normalize_url(url)?, Some(tls)).await
    }

    async fn attach(url: String, tls: Option<TlsOptions>) -> Result<TestServer> {
        let server = Self::from_inner(Arc::new(Inner {
            url,
            tls,
            container: None,
        }))?;
        server.wait_until_ready(DEFAULT_STARTUP_TIMEOUT).await?;
        Ok(server)
    }

    /// Starts a dedicated server in a new container with [`TestServerOptions::default`],
    /// ignoring `RAVENDB_TEST_URL`.
    pub async fn start() -> Result<TestServer> {
        Self::start_with(TestServerOptions::default().url(None)).await
    }

    /// Starts a dedicated server in a new container and waits until it answers, or attaches
    /// to the options' [`url`](TestServerOptions::url) if one is set. A container is removed
    /// when the last handle is dropped, or by the reaper when the process exits.
    pub async fn start_with(options: TestServerOptions) -> Result<TestServer> {
        if let Some(url) = &options.url {
            return Self::connect(url).await;
        }
        let inner = start_container(&options).await?;
        Self::from_inner(Arc::new(inner))
    }

    fn from_inner(inner: Arc<Inner>) -> Result<TestServer> {
        Ok(TestServer {
            http: http_client(inner.tls.as_ref())?,
            inner,
        })
    }

    /// The server URL, without a trailing slash, such as `http://127.0.0.1:55001`.
    pub fn url(&self) -> &str {
        &self.inner.url
    }

    /// The client certificate used for a secured server.
    pub fn tls(&self) -> Option<&TlsOptions> {
        self.inner.tls.as_ref()
    }

    /// A `ravendb_client::DocumentStore` for the server, without a default database (for
    /// server operations). Each call creates a new store.
    ///
    /// For a secured server the store uses the client certificate from [`tls`](Self::tls),
    /// and trusts its CA certificate, if it has one.
    pub fn store(&self) -> Result<ravendb_client::DocumentStore> {
        Ok(self.store_builder()?.initialize()?)
    }

    /// A store builder for the server, with its URL and, for a secured server, the client
    /// certificate set. Add settings (database, conventions) and call `initialize`.
    pub fn store_builder(&self) -> Result<ravendb_client::DocumentStoreBuilder> {
        let mut builder = ravendb_client::DocumentStore::builder().urls([self.url()]);
        if let Some(tls) = self.tls() {
            builder = builder.certificate(tls.certificate()?);
        }
        Ok(builder)
    }

    /// A handle for a server this crate didn't start and doesn't wait for (cluster nodes).
    pub(crate) fn unmanaged(url: String) -> Result<TestServer> {
        Self::from_inner(Arc::new(Inner {
            url,
            tls: None,
            container: None,
        }))
    }

    /// The name of the container this crate started for the server, if it started one.
    pub fn container_name(&self) -> Option<&str> {
        self.inner.container.as_ref().map(|c| c.name.as_str())
    }

    /// The server's version.
    pub async fn version(&self) -> Result<ServerVersion> {
        let url = format!("{}/build/version", self.url());
        let response = send(self.http.get(&url), "GET", &url).await?;
        response
            .json()
            .await
            .map_err(|source| Error::Http { url, source })
    }

    /// The names of all databases on the server.
    pub async fn database_names(&self) -> Result<Vec<String>> {
        #[derive(Deserialize)]
        #[serde(rename_all = "PascalCase")]
        struct Names {
            databases: Vec<String>,
        }
        let url = format!(
            "{}/databases?start=0&pageSize={}&namesOnly=true",
            self.url(),
            i32::MAX
        );
        let response = send(self.http.get(&url), "GET", &url).await?;
        let names: Names = response
            .json()
            .await
            .map_err(|source| Error::Http { url, source })?;
        Ok(names.databases)
    }

    /// Whether a database exists on the server.
    pub async fn database_exists(&self, name: &str) -> Result<bool> {
        let url = format!("{}/databases", self.url());
        let request = self.http.get(&url).query(&[("name", name)]);
        let response = request.send().await.map_err(|source| Error::Http {
            url: url.clone(),
            source,
        })?;
        match response.status().as_u16() {
            404 => Ok(false),
            _ => check(response, "GET", &url).await.map(|_| true),
        }
    }

    /// Creates a database with a unique name, such as `test_6f1c…`. It is hard-deleted when
    /// the returned [`TestDatabase`] is dropped, or explicitly with [`TestDatabase::delete`].
    ///
    /// Creations are throttled and retried as described at
    /// [`create_database_named`](Self::create_database_named).
    pub async fn create_database(&self) -> Result<TestDatabase> {
        self.create_database_named(&unique_database_name("test"))
            .await
    }

    /// Creates a database with the given name (`PUT /admin/databases`, replication factor 1).
    /// Fails if it already exists. It is hard-deleted like one from
    /// [`create_database`](Self::create_database).
    ///
    /// A test process creates at most four databases at a time, and a creation the server
    /// answers with `408` (a freshly started server does when many tests create databases at
    /// once) is retried, up to four attempts in all.
    pub async fn create_database_named(&self, name: &str) -> Result<TestDatabase> {
        let record = serde_json::json!({
            "DatabaseName": name,
            "Disabled": false,
            "Encrypted": false,
            "Settings": {},
        });
        self.put_database(name, &record, 1).await?;
        Ok(TestDatabase::new(self.clone(), name.to_owned()))
    }

    /// Creates a database from a full record (port of the `CreateDatabaseOperation` C#'s test
    /// driver sends after `PreConfigureDatabase`). The replication factor is the record's
    /// topology's, or 1. Throttled, retried and deleted like
    /// [`create_database_named`](Self::create_database_named).
    pub async fn create_database_from_record(
        &self,
        record: &DatabaseRecord,
    ) -> Result<TestDatabase> {
        let name = record.database_name.clone();
        if name.trim().is_empty() {
            return Err(Error::Config("the database record has no name".into()));
        }
        let replication_factor = record
            .topology
            .as_ref()
            .map(|t| t.replication_factor)
            .filter(|&f| f > 0)
            .unwrap_or(1);
        let body = serde_json::to_value(record)
            .map_err(|e| Error::Config(format!("could not serialize the database record: {e}")))?;
        self.put_database(&name, &body, replication_factor).await?;
        Ok(TestDatabase::new(self.clone(), name))
    }

    /// `PUT /admin/databases`, a few at a time, retried while the server answers `408`.
    async fn put_database(
        &self,
        name: &str,
        record: &serde_json::Value,
        replication_factor: i32,
    ) -> Result<()> {
        let _permit = CREATING
            .acquire()
            .await
            .expect("the semaphore is never closed");
        let url = format!("{}/admin/databases", self.url());
        let replication_factor = replication_factor.to_string();
        let mut attempt = 0;
        loop {
            attempt += 1;
            let raft_request_id = uuid::Uuid::new_v4().to_string();
            let request = self
                .http
                .put(&url)
                .query(&[
                    ("name", name),
                    ("replicationFactor", &replication_factor),
                    ("raft-request-id", &raft_request_id),
                ])
                .json(record);
            match send(request, "PUT", &url).await {
                Ok(_) => return Ok(()),
                Err(Error::Server { status: 408, .. }) if attempt < CREATE_ATTEMPTS => {
                    // The server may have created the database before it timed out waiting
                    // for the index notification.
                    if self.wait_for_database(name, TIMED_OUT_CREATION_GRACE).await {
                        return Ok(());
                    }
                }
                Err(Error::Server {
                    type_name: Some(type_name),
                    ..
                }) if attempt > 1 && type_name.ends_with("ConcurrencyException") => {
                    // "already exists": an earlier attempt that timed out went through.
                    return Ok(());
                }
                Err(e) => return Err(e),
            }
        }
    }

    /// Whether the database shows up within `timeout`.
    async fn wait_for_database(&self, name: &str, timeout: Duration) -> bool {
        let started = Instant::now();
        loop {
            if let Ok(true) = self.database_exists(name).await {
                return true;
            }
            if started.elapsed() > timeout {
                return false;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }

    /// Waits until the server answers `GET /setup/alive` and `GET /databases`.
    pub(crate) async fn wait_until_ready(&self, timeout: Duration) -> Result<()> {
        let started = Instant::now();
        let mut last_container_check = Instant::now();
        loop {
            let reason = match self.probe().await {
                Ok(()) => return Ok(()),
                Err(e) => e,
            };
            if let Some(name) = self.container_name()
                && last_container_check.elapsed() > Duration::from_secs(2)
            {
                last_container_check = Instant::now();
                if docker::is_running(name).await == Some(false) {
                    return Err(self
                        .not_ready(timeout, "the container exited".to_owned())
                        .await);
                }
            }
            if started.elapsed() > timeout {
                return Err(self.not_ready(timeout, reason).await);
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }

    async fn probe(&self) -> std::result::Result<(), String> {
        for path in ["/setup/alive", "/databases?namesOnly=true&pageSize=1"] {
            let url = format!("{}{path}", self.url());
            let response = self
                .http
                .get(&url)
                .timeout(Duration::from_secs(5))
                .send()
                .await
                .map_err(|e| format!("GET {path}: {e}"))?;
            if !response.status().is_success() {
                return Err(format!("GET {path} answered {}", response.status()));
            }
        }
        Ok(())
    }

    async fn not_ready(&self, timeout: Duration, reason: String) -> Error {
        let logs = match self.container_name() {
            Some(name) => format!(
                "\n--- last lines of `docker logs {name}` ---\n{}",
                docker::logs_tail(name).await
            ),
            None => String::new(),
        };
        Error::NotReady {
            url: self.url().to_owned(),
            timeout,
            reason,
            logs,
        }
    }

    pub(crate) fn http(&self) -> &reqwest::Client {
        &self.http
    }
}

async fn init_shared() -> Result<Arc<Inner>> {
    let configured = CONFIGURED.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let options = configured.unwrap_or_default();
    if let Some(url) = &options.url {
        let server = TestServer::connect(url).await?;
        return Ok(server.inner);
    }
    Ok(Arc::new(start_container(&options).await?))
}

/// A database name that no other test uses: `<prefix>_<uuid>`.
pub(crate) fn unique_database_name(prefix: &str) -> String {
    format!("{prefix}_{}", uuid::Uuid::new_v4().simple())
}

async fn start_container(options: &TestServerOptions) -> Result<Inner> {
    let license = options.resolve_license()?;
    let settings = options.settings_env();
    let spec = ServerSpec {
        image: &options.image,
        license: license.as_deref(),
        settings: &settings,
    };
    let (container, url) = docker::run_server(&spec).await?;
    let server = TestServer::from_inner(Arc::new(Inner {
        url,
        tls: None,
        container: Some(container),
    }))?;
    server.wait_until_ready(options.startup_timeout).await?;
    let inner = Arc::into_inner(server.inner).expect("no other handle exists yet");
    Ok(inner)
}

pub(crate) fn non_empty_env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.trim().is_empty())
}

/// `RAVEN_License`, else the contents of the file named by `RAVENDB_TEST_LICENSE_FILE`.
pub(crate) fn license_from_env() -> Option<String> {
    non_empty_env(LICENSE_ENV).or_else(|| license_from_file(&non_empty_env(LICENSE_FILE_ENV)?))
}

fn license_from_file(path: &str) -> Option<String> {
    match std::fs::read_to_string(path) {
        Ok(text) if !text.trim().is_empty() => Some(compact_json(&text)),
        Ok(_) => None,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => {
            eprintln!("ravendb-test-driver: ignoring the license file {path}: {e}");
            None
        }
    }
}

/// The license as one line of JSON, so it passes cleanly through environment variables. Text
/// that isn't JSON is passed on as is, for the server to reject with its own message.
fn compact_json(text: &str) -> String {
    serde_json::from_str::<serde_json::Value>(text)
        .map(|v| v.to_string())
        .unwrap_or_else(|_| text.trim().to_owned())
}

/// Checks that `url` is an absolute http(s) URL and strips trailing slashes.
pub(crate) fn normalize_url(url: &str) -> Result<String> {
    let trimmed = url.trim().trim_end_matches('/');
    let parsed = reqwest::Url::parse(trimmed)
        .map_err(|e| Error::Config(format!("{trimmed:?} is not a valid server URL: {e}")))?;
    match parsed.scheme() {
        "http" | "https" => Ok(trimmed.to_owned()),
        other => Err(Error::Config(format!(
            "{trimmed:?}: expected an http or https URL, got scheme {other:?}"
        ))),
    }
}

/// The HTTP client used for every request to test servers.
///
/// No idle connections are kept, so a client is never tied to a tokio runtime that has shut
/// down (each `#[tokio::test]` has its own runtime). Proxies are ignored: test servers are local.
pub(crate) fn http_client(tls: Option<&TlsOptions>) -> Result<reqwest::Client> {
    let mut builder = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(120))
        .pool_max_idle_per_host(0)
        .no_proxy();
    if let Some(tls) = tls {
        builder = tls.apply(builder)?;
    }
    builder.build().map_err(|source| Error::Http {
        url: String::new(),
        source,
    })
}

/// Sends a request and turns an error status into [`Error::Server`].
pub(crate) async fn send(
    request: reqwest::RequestBuilder,
    method: &str,
    url: &str,
) -> Result<reqwest::Response> {
    let response = request.send().await.map_err(|source| Error::Http {
        url: url.to_owned(),
        source,
    })?;
    check(response, method, url).await
}

pub(crate) async fn check(
    response: reqwest::Response,
    method: &str,
    url: &str,
) -> Result<reqwest::Response> {
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    let body = response.text().await.unwrap_or_default();
    let (type_name, message) = parse_error_body(&body);
    Err(Error::Server {
        method: method.to_owned(),
        url: url.to_owned(),
        status: status.as_u16(),
        type_name,
        message,
    })
}

/// RavenDB error bodies look like `{"Url":…,"Type":…,"Message":…,"Error":…}`.
fn parse_error_body(body: &str) -> (Option<String>, String) {
    #[derive(Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct ErrorBody {
        #[serde(rename = "Type")]
        type_name: Option<String>,
        message: Option<String>,
    }
    match serde_json::from_str::<ErrorBody>(body) {
        Ok(ErrorBody {
            type_name,
            message: Some(message),
        }) => (type_name, message),
        _ => (None, body.trim().chars().take(2000).collect()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_urls() {
        assert_eq!(
            normalize_url("http://localhost:8080/").unwrap(),
            "http://localhost:8080"
        );
        assert_eq!(
            normalize_url(" http://10.0.0.5:8080 ").unwrap(),
            "http://10.0.0.5:8080"
        );
        assert!(matches!(
            normalize_url("localhost:8080"),
            Err(Error::Config(_))
        ));
        assert!(matches!(normalize_url("not a url"), Err(Error::Config(_))));
        assert!(matches!(
            normalize_url("ftp://a.example"),
            Err(Error::Config(_))
        ));
        assert_eq!(
            normalize_url("https://a.example:443/").unwrap(),
            "https://a.example:443"
        );
    }

    #[test]
    fn parses_ravendb_error_bodies() {
        let body = r#"{"Url":"/admin/databases?name=x","Type":"Raven.Client.Exceptions.ConcurrencyException","Message":"Database 'x' already exists!","Error":"..."}"#;
        let (type_name, message) = parse_error_body(body);
        assert_eq!(
            type_name.as_deref(),
            Some("Raven.Client.Exceptions.ConcurrencyException")
        );
        assert_eq!(message, "Database 'x' already exists!");

        let (type_name, message) = parse_error_body("  plain text  ");
        assert_eq!(type_name, None);
        assert_eq!(message, "plain text");
    }

    #[test]
    fn license_file_is_compacted_and_missing_file_is_none() {
        let dir =
            std::env::temp_dir().join(format!("ravendb-license-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("license.json");
        std::fs::write(
            &path,
            "{\n  \"Id\": \"x\",\n  \"Keys\": [\"a\", \"b\"]\n}\n",
        )
        .unwrap();
        assert_eq!(
            super::license_from_file(path.to_str().unwrap()).as_deref(),
            Some(r#"{"Id":"x","Keys":["a","b"]}"#)
        );
        assert_eq!(
            super::license_from_file(dir.join("absent.json").to_str().unwrap()),
            None
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn options_debug_hides_the_license() {
        let options = ServerOptions::default().license("{secret}");
        let text = format!("{options:?}");
        assert!(!text.contains("secret"), "{text}");
        assert!(text.contains("<set>"), "{text}");
    }

    #[test]
    fn settings_become_raven_environment_variables() {
        assert_eq!(
            setting_env_name("Indexing.MapBatchSize"),
            "RAVEN_Indexing_MapBatchSize"
        );
        assert_eq!(
            setting_env_name("--Security.UnsecuredAccessAllowed"),
            "RAVEN_Security_UnsecuredAccessAllowed"
        );
        assert_eq!(setting_env_name("RAVEN_RunInMemory"), "RAVEN_RunInMemory");
        let options = TestServerOptions::default()
            .setting("Indexing.MapBatchSize", "128")
            .setting("RunInMemory", "true");
        assert_eq!(
            options.settings_env(),
            [
                ("RAVEN_Indexing_MapBatchSize".to_owned(), "128".to_owned()),
                ("RAVEN_RunInMemory".to_owned(), "true".to_owned()),
            ]
        );
    }

    #[test]
    fn license_sources_resolve() {
        let options = TestServerOptions::default().without_license();
        assert_eq!(options.resolve_license().unwrap(), None);
        let options = options.license("{\"Id\":\"x\"}");
        assert_eq!(
            options.resolve_license().unwrap().as_deref(),
            Some("{\"Id\":\"x\"}")
        );
        let missing = std::env::temp_dir().join(format!("absent-{}.json", uuid::Uuid::new_v4()));
        let options = options.license_file(&missing);
        assert!(matches!(options.resolve_license(), Err(Error::Config(_))));
        assert!(format!("{options:?}").contains("<file "), "{options:?}");
    }

    #[test]
    fn url_option_overrides_the_environment() {
        let options = TestServerOptions::default().url(Some("http://127.0.0.1:1"));
        assert_eq!(options.url.as_deref(), Some("http://127.0.0.1:1"));
        assert_eq!(options.url(None).url, None);
    }

    #[test]
    fn server_version_deserializes() {
        let json = r#"{"BuildVersion":62114,"ProductVersion":"6.2","CommitHash":"d7ec17d","FullVersion":"6.2.24"}"#;
        let v: ServerVersion = serde_json::from_str(json).unwrap();
        assert_eq!(v.full_version, "6.2.24");
        assert_eq!(v.product_version, "6.2");
        assert_eq!(v.build_version, 62114);
    }
}
