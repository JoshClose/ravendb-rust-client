//! [`TestServer`]: a RavenDB server for tests, shared per process or dedicated.

use crate::database::TestDatabase;
use crate::default_image::DEFAULT_IMAGE;
use crate::docker::{self, Container, ServerSpec};
use crate::error::{Error, Result};
use crate::tls::TlsOptions;
use serde::Deserialize;
use std::fmt;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::OnceCell;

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

/// How to start a dedicated server with [`TestServer::start_with`].
///
/// [`ServerOptions::default`] reads the environment: the image from `RAVENDB_TEST_IMAGE`
/// (else [`DEFAULT_IMAGE`]) and the license from `RAVEN_License`, else from the file named by
/// `RAVENDB_TEST_LICENSE_FILE`.
#[derive(Clone)]
pub struct ServerOptions {
    image: String,
    license: Option<String>,
    startup_timeout: Duration,
}

impl Default for ServerOptions {
    fn default() -> Self {
        Self {
            image: non_empty_env(IMAGE_ENV).unwrap_or_else(|| DEFAULT_IMAGE.to_owned()),
            license: license_from_env(),
            startup_timeout: DEFAULT_STARTUP_TIMEOUT,
        }
    }
}

impl fmt::Debug for ServerOptions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ServerOptions")
            .field("image", &self.image)
            .field("license", &self.license.as_ref().map(|_| "<set>"))
            .field("startup_timeout", &self.startup_timeout)
            .finish()
    }
}

impl ServerOptions {
    /// The Docker image to start, such as `ravendb/ravendb:7.2.11-ubuntu.24.04-x64`.
    pub fn image(mut self, image: impl Into<String>) -> Self {
        self.image = image.into();
        self
    }

    /// A RavenDB license (its JSON text), passed to the server as `RAVEN_License`.
    pub fn license(mut self, license: impl Into<String>) -> Self {
        self.license = Some(license.into());
        self
    }

    /// How long to wait for the server to answer after its container starts (default 120 s).
    /// Pulling the image is not included.
    pub fn startup_timeout(mut self, timeout: Duration) -> Self {
        self.startup_timeout = timeout;
        self
    }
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
    /// On first use it either attaches to `RAVENDB_TEST_URL`, or starts a container from
    /// `RAVENDB_TEST_IMAGE` (default [`DEFAULT_IMAGE`]) on a free port, and waits until the
    /// server answers. The container is removed shortly after the process exits, even if tests
    /// panic (see the crate documentation). If startup fails, every later call in the process
    /// returns the same error without retrying.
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

    /// Starts a dedicated server with [`ServerOptions::default`].
    pub async fn start() -> Result<TestServer> {
        Self::start_with(ServerOptions::default()).await
    }

    /// Starts a dedicated server in a new container and waits until it answers. The container
    /// is removed when the last handle is dropped, or by the reaper when the process exits.
    pub async fn start_with(options: ServerOptions) -> Result<TestServer> {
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
    pub async fn create_database(&self) -> Result<TestDatabase> {
        let name = format!("test_{}", uuid::Uuid::new_v4().simple());
        self.create_database_named(&name).await
    }

    /// Creates a database with the given name (`PUT /admin/databases`, replication factor 1).
    /// Fails if it already exists. It is hard-deleted like one from
    /// [`create_database`](Self::create_database).
    pub async fn create_database_named(&self, name: &str) -> Result<TestDatabase> {
        let url = format!("{}/admin/databases", self.url());
        let raft_request_id = uuid::Uuid::new_v4().to_string();
        let record = serde_json::json!({
            "DatabaseName": name,
            "Disabled": false,
            "Encrypted": false,
            "Settings": {},
        });
        let request = self
            .http
            .put(&url)
            .query(&[
                ("name", name),
                ("replicationFactor", "1"),
                ("raft-request-id", &raft_request_id),
            ])
            .json(&record);
        send(request, "PUT", &url).await?;
        Ok(TestDatabase::new(self.clone(), name.to_owned()))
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
    if let Some(url) = non_empty_env(URL_ENV) {
        let server = TestServer::connect(&url).await?;
        return Ok(server.inner);
    }
    Ok(Arc::new(start_container(&ServerOptions::default()).await?))
}

async fn start_container(options: &ServerOptions) -> Result<Inner> {
    let spec = ServerSpec {
        image: &options.image,
        license: options.license.as_deref(),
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
    fn server_version_deserializes() {
        let json = r#"{"BuildVersion":62114,"ProductVersion":"6.2","CommitHash":"d7ec17d","FullVersion":"6.2.24"}"#;
        let v: ServerVersion = serde_json::from_str(json).unwrap();
        assert_eq!(v.full_version, "6.2.24");
        assert_eq!(v.product_version, "6.2");
        assert_eq!(v.build_version, 62114);
    }
}
