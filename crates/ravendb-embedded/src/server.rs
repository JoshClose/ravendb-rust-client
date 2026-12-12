//! Port of `Raven.Embedded/EmbeddedServer.cs`.

use crate::download::{default_server_directory, ensure_server};
use crate::error::{Error, Result};
use crate::options::{DatabaseOptions, ServerOptions};
use crate::process::{self, ServerProcessExited, Startup};
use crate::runner;
use ravendb_client::DocumentStore;
use ravendb_client::server_wide::operations::CreateDatabaseOperation;
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tokio::sync::watch;

/// How often the process watcher checks whether the server exited.
const EXIT_POLL_INTERVAL: Duration = Duration::from_millis(100);

/// What the server is told on standard input to shut down (C#'s graceful shutdown).
const SHUTDOWN_COMMAND: &str = "shutdown no-confirmation";

type ExitHandler = Arc<dyn Fn(&ServerProcessExited) + Send + Sync>;

/// A RavenDB server running as a child process of this program: a port of `EmbeddedServer`.
///
/// [`start`](Self::start) downloads the official server package for this platform (once; it
/// is cached), starts `Raven.Server` and waits until it listens.
/// [`document_store`](Self::document_store) gives a store for a database on it, creating the
/// database if needed.
///
/// C# has one global `EmbeddedServer.Instance` that is started once. Here each
/// `EmbeddedServer` value is a server; clones share it, and the last clone dropped shuts it
/// down (blocking for up to [`graceful_shutdown_timeout`] plus [`process_kill_timeout`]).
/// Prefer calling [`stop`](Self::stop), which waits without blocking. The server also exits
/// by itself when this program exits, even if it crashes (`Embedded.ParentProcessId`).
///
/// [`graceful_shutdown_timeout`]: ServerOptions::graceful_shutdown_timeout
/// [`process_kill_timeout`]: ServerOptions::process_kill_timeout
///
/// ```no_run
/// use ravendb_embedded::{EmbeddedServer, LicensingOptions, ServerOptions};
///
/// # async fn demo() -> ravendb_embedded::Result<()> {
/// let server = EmbeddedServer::start(
///     ServerOptions::new()
///         .data_directory("target/ravendb")
///         .licensing(LicensingOptions::new().eula_accepted(true)),
/// )
/// .await?;
/// println!("RavenDB is listening on {}", server.url()?);
///
/// let store = server.document_store("Northwind").await?;
/// // ... use the store ...
/// server.stop().await?;
/// # let _ = store;
/// # Ok(()) }
/// ```
#[derive(Clone)]
pub struct EmbeddedServer {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for EmbeddedServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let running = self.inner.running();
        f.debug_struct("EmbeddedServer")
            .field("executable", &self.inner.executable)
            .field("url", &running.as_ref().map(|r| r.url.clone()))
            .field("process_id", &running.as_ref().map(|r| r.process_id))
            .finish()
    }
}

struct Inner {
    options: ServerOptions,
    executable: PathBuf,
    running: Mutex<Option<Running>>,
    stores: Mutex<HashMap<String, DocumentStore>>,
    exit_handlers: Arc<Mutex<Vec<ExitHandler>>>,
}

/// A started server process.
struct Running {
    url: String,
    process_id: u32,
    child: Arc<Mutex<Child>>,
    stdin: Option<ChildStdin>,
    exited: watch::Receiver<Option<ServerProcessExited>>,
}

impl Inner {
    fn running(&self) -> MutexGuard<'_, Option<Running>> {
        self.running.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn stores(&self) -> MutexGuard<'_, HashMap<String, DocumentStore>> {
        self.stores.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        if let Some(running) = self.running().take() {
            shutdown(
                running,
                self.options.graceful_shutdown_timeout,
                self.options.process_kill_timeout,
            );
        }
    }
}

impl EmbeddedServer {
    /// Port of `StartServer`: gets the server (downloading the package into
    /// [`server_directory`](ServerOptions::server_directory) if it holds no server yet),
    /// starts it, and returns once it reports the URL it listens on.
    ///
    /// Fails with [`Error::InvalidOptions`] for inconsistent options, [`Error::Download`] or
    /// [`Error::Extract`] if the server can't be fetched, and [`Error::Start`] (with the
    /// server's output) if the process exits or stays silent for
    /// [`max_server_startup_time_duration`](ServerOptions::max_server_startup_time_duration).
    pub async fn start(options: ServerOptions) -> Result<EmbeddedServer> {
        // Fail on inconsistent options before downloading anything.
        runner::launch(&options, std::process::id())?;
        let directory = match &options.server_directory {
            Some(directory) => directory.clone(),
            None => default_server_directory(&options.server_version)?,
        };
        let url = match &options.download_url {
            Some(url) => url.clone(),
            None => crate::download::download_url(&options.server_version)?,
        };
        let executable = ensure_server(&directory, &url).await?;

        let inner = Arc::new(Inner {
            options,
            executable,
            running: Mutex::new(None),
            stores: Mutex::new(HashMap::new()),
            exit_handlers: Arc::new(Mutex::new(Vec::new())),
        });
        let running = run(&inner, None).await?;
        *inner.running() = Some(running);
        Ok(EmbeddedServer { inner })
    }

    /// Port of `GetServerUriAsync`: the URL the server listens on, such as
    /// `http://127.0.0.1:53412` (no trailing slash). Fails with [`Error::Stopped`] after
    /// [`stop`](Self::stop).
    pub fn url(&self) -> Result<String> {
        self.inner
            .running()
            .as_ref()
            .map(|r| r.url.clone())
            .ok_or(Error::Stopped)
    }

    /// Port of `GetServerProcessIdAsync`: the server's process ID.
    pub fn server_process_id(&self) -> Result<u32> {
        self.inner
            .running()
            .as_ref()
            .map(|r| r.process_id)
            .ok_or(Error::Stopped)
    }

    /// The server executable that runs (in the server directory).
    pub fn executable(&self) -> &Path {
        &self.inner.executable
    }

    /// Port of `GetDocumentStoreAsync(string)`: a store for `database`, which is created if it
    /// doesn't exist. Stores are cached per database name, so asking again gives a clone of
    /// the same store until it is closed.
    pub async fn document_store(&self, database: &str) -> Result<DocumentStore> {
        self.document_store_with(DatabaseOptions::new(database))
            .await
    }

    /// Port of `GetDocumentStoreAsync(DatabaseOptions)`: a store for the database `options`
    /// names, created from its record unless
    /// [`skip_creating_database`](DatabaseOptions::skip_creating_database) is set (a database
    /// that already exists is fine). The store has the topology cache disabled and, on a
    /// secured server, the client certificate.
    pub async fn document_store_with(&self, options: DatabaseOptions) -> Result<DocumentStore> {
        let name = options.database_record.database_name.clone();
        if name.trim().is_empty() {
            return Err(Error::InvalidOptions(
                "the database name is mandatory".to_owned(),
            ));
        }
        if let Some(store) = self.cached_store(&name) {
            return Ok(store);
        }
        let url = self.url()?;
        tracing::info!(database = %name, "creating a document store");

        let conventions = options
            .conventions
            .unwrap_or_default()
            .to_builder()
            .disable_topology_cache(true)
            .build()?;
        let mut builder = DocumentStore::builder()
            .urls([url])
            .database(name.clone())
            .conventions(conventions);
        if let Some(security) = &self.inner.options.security {
            builder = builder.certificate(security.client_certificate.clone());
        }
        let store = builder.initialize()?;

        if !options.skip_creating_database {
            let create = async {
                let operation = CreateDatabaseOperation::new(options.database_record)?;
                store.maintenance().server().send(operation).await
            };
            match create.await {
                Ok(_) => {}
                // The database already exists.
                Err(ravendb_client::Error::Concurrency { .. }) => {
                    tracing::info!(database = %name, "the database already exists");
                }
                Err(error) => {
                    store.close().await;
                    return Err(error.into());
                }
            }
        }

        // Another task may have created a store for the same database meanwhile: keep one.
        let existing = {
            let mut stores = self.inner.stores();
            match stores.get(&name) {
                Some(existing) if !existing.is_closed() => Some(existing.clone()),
                _ => {
                    stores.insert(name, store.clone());
                    None
                }
            }
        };
        match existing {
            Some(existing) => {
                store.close().await;
                Ok(existing)
            }
            None => Ok(store),
        }
    }

    fn cached_store(&self, name: &str) -> Option<DocumentStore> {
        let mut stores = self.inner.stores();
        match stores.get(name) {
            Some(store) if !store.is_closed() => Some(store.clone()),
            Some(_) => {
                // Closed by its owner (C# removes it from the cache in `AfterDispose`).
                stores.remove(name);
                None
            }
            None => None,
        }
    }

    /// Port of `RestartServerAsync`: shuts the server down and starts it again.
    ///
    /// Unlike C#, the server comes back on the URL it had, even when it picked a free port
    /// at the first start, so the stores already handed out keep working.
    pub async fn restart(&self) -> Result<()> {
        let previous = self.inner.running().take().ok_or(Error::Stopped)?;
        let url = previous.url.clone();
        let (graceful, kill) = self.timeouts();
        tokio::task::spawn_blocking(move || shutdown(previous, graceful, kill))
            .await
            .map_err(|e| Error::Start(format!("shutting the server down failed: {e}")))?;
        let running = run(&self.inner, Some(&url)).await?;
        let conflicting = {
            let mut slot = self.inner.running();
            if slot.is_some() {
                Some(running)
            } else {
                *slot = Some(running);
                None
            }
        };
        if let Some(running) = conflicting {
            tokio::task::spawn_blocking(move || shutdown(running, graceful, kill))
                .await
                .ok();
            return Err(Error::InvalidOptions(
                "the server changed while restarting it; restart() was called concurrently"
                    .to_owned(),
            ));
        }
        Ok(())
    }

    /// Port of `Dispose`: closes the stores this server handed out, then shuts the server
    /// down. It is asked to shut down on standard input; if it hasn't exited after
    /// [`graceful_shutdown_timeout`](ServerOptions::graceful_shutdown_timeout), it is killed.
    /// Stopping a stopped server does nothing.
    pub async fn stop(&self) -> Result<()> {
        let stores: Vec<DocumentStore> = self.inner.stores().drain().map(|(_, s)| s).collect();
        for store in stores {
            store.close().await;
        }
        let Some(running) = self.inner.running().take() else {
            return Ok(());
        };
        let (graceful, kill) = self.timeouts();
        tokio::task::spawn_blocking(move || shutdown(running, graceful, kill))
            .await
            .map_err(|e| Error::Start(format!("shutting the server down failed: {e}")))
    }

    /// Port of the `ServerProcessExited` event: `handler` runs on a background thread each
    /// time the server process exits, whether [`stop`](Self::stop) or
    /// [`restart`](Self::restart) ended it or it crashed.
    pub fn on_process_exited(
        &self,
        handler: impl Fn(&ServerProcessExited) + Send + Sync + 'static,
    ) {
        self.inner
            .exit_handlers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(Arc::new(handler));
    }

    /// Port of `OpenStudioInBrowser`: opens the server's Studio in the default browser.
    pub fn open_studio_in_browser(&self) -> Result<()> {
        let url = format!("{}/studio/index.html?disableAnalytics=true", self.url()?);
        open_browser(&url).map_err(|e| Error::io(format!("opening {url}"), e))
    }

    fn timeouts(&self) -> (Duration, Duration) {
        (
            self.inner.options.graceful_shutdown_timeout,
            self.inner.options.process_kill_timeout,
        )
    }
}

/// Port of `RavenServerRunner.RunAsync` and `EmbeddedServer.RunServer`: starts the process
/// and waits for the URL it reports. `server_url` replaces the configured URL (for restarts).
async fn run(inner: &Inner, server_url: Option<&str>) -> Result<Running> {
    let options = match server_url {
        Some(url) => inner.options.clone().server_url(url),
        None => inner.options.clone(),
    };
    let launch = runner::launch(&options, std::process::id())?;

    let mut command = Command::new(&inner.executable);
    command
        .args(&launch.args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (key, _) in std::env::vars_os() {
        if runner::is_removed_env(&key) {
            command.env_remove(key);
        }
    }
    command.envs(launch.env.iter().map(|(k, v)| (k, v)));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW, like C#'s CreateNoWindow.
        command.creation_flags(0x0800_0000);
    }

    let mut child = command.spawn().map_err(|e| {
        Error::Start(format!(
            "Unable to execute the RavenDB server {}: {e}",
            inner.executable.display()
        ))
    })?;
    let process_id = child.id();
    tracing::info!(pid = process_id, "started the RavenDB server process");

    let stdin = child.stdin.take();
    let stdout = child.stdout.take().expect("stdout is piped");
    let stderr = child.stderr.take().expect("stderr is piped");
    let (stdout_log, startup) = process::read_stdout(stdout, process_id);
    let (stderr_log, stderr_reader) = process::read_stderr(stderr, process_id);
    let child = Arc::new(Mutex::new(child));
    let exited = watch_exit(child.clone(), process_id, inner.exit_handlers.clone());

    let timeout = options.max_server_startup_time_duration;
    let reason = match tokio::time::timeout(timeout, startup).await {
        Ok(Ok(Startup::Url(url))) => {
            tracing::info!(pid = process_id, url = %url, "the RavenDB server is listening");
            return Ok(Running {
                url,
                process_id,
                child,
                stdin,
                exited,
            });
        }
        Ok(_) => "the process exited before it reported its URL".to_owned(),
        Err(_) => format!("it did not report its URL within {timeout:?}"),
    };

    let running = Running {
        url: String::new(),
        process_id,
        child,
        stdin,
        exited: exited.clone(),
    };
    let (graceful, kill) = (
        options.graceful_shutdown_timeout,
        options.process_kill_timeout,
    );
    let error = tokio::task::spawn_blocking(move || {
        shutdown(running, graceful, kill);
        // The process is gone, so standard error ends; don't wait long for a stray child
        // process that kept the pipe open.
        let deadline = Instant::now() + Duration::from_secs(2);
        while !stderr_reader.is_finished() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        stderr_log.text()
    })
    .await
    .unwrap_or_default();
    let status = exited
        .borrow()
        .as_ref()
        .and_then(|e| e.exit_status)
        .map(|s| format!(" ({s})"))
        .unwrap_or_default();
    Err(Error::Start(process::startup_error_message(
        &format!("{reason}{status}"),
        &stdout_log.text(),
        &error,
    )))
}

/// Watches the process on a thread: once it exits, publishes how and runs the exit handlers.
fn watch_exit(
    child: Arc<Mutex<Child>>,
    process_id: u32,
    handlers: Arc<Mutex<Vec<ExitHandler>>>,
) -> watch::Receiver<Option<ServerProcessExited>> {
    let (tx, rx) = watch::channel(None);
    std::thread::Builder::new()
        .name(format!("ravendb-server-{process_id}-watch"))
        .spawn(move || {
            let exit_status = loop {
                let status = child.lock().unwrap_or_else(|e| e.into_inner()).try_wait();
                match status {
                    Ok(Some(status)) => break Some(status),
                    Ok(None) => std::thread::sleep(EXIT_POLL_INTERVAL),
                    Err(error) => {
                        tracing::warn!(pid = process_id, %error, "can't watch the server process");
                        break None;
                    }
                }
            };
            tracing::info!(
                pid = process_id,
                ?exit_status,
                "the RavenDB server process exited"
            );
            let event = ServerProcessExited {
                process_id,
                exit_status,
            };
            tx.send_replace(Some(event.clone()));
            let handlers: Vec<ExitHandler> =
                handlers.lock().unwrap_or_else(|e| e.into_inner()).clone();
            for handler in handlers {
                handler(&event);
            }
        })
        .expect("spawning a thread to watch the server process");
    rx
}

/// Port of `ShutdownServerProcess` (blocking): asks the server to shut down on standard input,
/// waits up to `graceful`, then kills it and waits up to `kill`.
fn shutdown(mut running: Running, graceful: Duration, kill: Duration) {
    let has_exited = |running: &Running| running.exited.borrow().is_some();
    if has_exited(&running) {
        return;
    }
    let pid = running.process_id;
    tracing::info!(pid, "shutting the RavenDB server down");
    if let Some(mut stdin) = running.stdin.take() {
        // C# writes the command and closes standard input.
        let written = writeln!(stdin, "{SHUTDOWN_COMMAND}").and_then(|()| stdin.flush());
        drop(stdin);
        if written.is_ok() && wait_for_exit(&running, graceful) {
            return;
        }
    }
    tracing::info!(pid, "killing the RavenDB server");
    let killed = running
        .child
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .kill();
    if let Err(error) = killed {
        tracing::info!(pid, %error, "killing the RavenDB server failed");
    }
    if !wait_for_exit(&running, kill) {
        tracing::warn!(
            pid,
            ?kill,
            "the RavenDB server did not exit after it was killed"
        );
    }
}

fn wait_for_exit(running: &Running, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        if running.exited.borrow().is_some() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn open_browser(url: &str) -> std::io::Result<()> {
    let mut command = if cfg!(windows) {
        let mut command = Command::new("cmd");
        command.args(["/c", "start", "Stop & look at Studio", url]);
        command
    } else if cfg!(target_os = "macos") {
        let mut command = Command::new("open");
        command.arg(url);
        command
    } else {
        let mut command = Command::new("xdg-open");
        command.arg(url);
        command
    };
    command.spawn().map(drop)
}
