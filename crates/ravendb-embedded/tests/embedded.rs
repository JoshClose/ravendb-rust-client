//! Downloads the official server package, runs it and talks to it. Needs network access the
//! first time (about 110 MB); set `RAVENDB_EMBEDDED_SERVER_DIR` to keep the unpacked server
//! between runs, otherwise it goes to a temporary directory that is removed afterwards.
//!
//! The behavior follows C#'s `Raven.Embedded/EmbeddedServer.cs` (the upstream embedded tests
//! are read for behavior only, not copied).

use ravendb_client::documents::commands::{GetDocumentsCommand, PutDocumentCommand};
use ravendb_client::server_wide::operations::GetDatabaseNamesOperation;
use ravendb_client::{DocumentStore, RavenCommand};
use ravendb_embedded::{
    DatabaseOptions, EmbeddedServer, Error, LicensingOptions, ServerOptions, ServerProcessExited,
};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// A directory removed when dropped (retrying, since Windows may hold the server's files for
/// a moment after it exits).
struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> TempDir {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "ravendb-embedded-test-{name}-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        for _ in 0..50 {
            if std::fs::remove_dir_all(&self.0).is_ok() || !self.0.exists() {
                return;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        eprintln!("could not remove {}", self.0.display());
    }
}

/// The server directory: `RAVENDB_EMBEDDED_SERVER_DIR`, or a temporary one.
fn server_directory() -> (PathBuf, Option<TempDir>) {
    match std::env::var_os("RAVENDB_EMBEDDED_SERVER_DIR").filter(|v| !v.is_empty()) {
        Some(dir) => (PathBuf::from(dir), None),
        None => {
            let temp = TempDir::new("server");
            (temp.path().join("server"), Some(temp))
        }
    }
}

async fn put(store: &DocumentStore, id: &str, name: &str) -> TestResult {
    let body = json!({ "Name": name, "@metadata": { "@collection": "Users" } });
    let mut command = PutDocumentCommand::new(id, None, &body)?;
    store
        .request_executor(None)?
        .execute(&mut command, None)
        .await?;
    Ok(())
}

async fn name_of(store: &DocumentStore, id: &str) -> Result<String, Box<dyn std::error::Error>> {
    let mut command = GetDocumentsCommand::new(id);
    store
        .request_executor(None)?
        .execute(&mut command, None)
        .await?;
    let result = command.into_result().ok_or("the document is missing")?;
    Ok(result.results[0]["Name"]
        .as_str()
        .ok_or("no Name")?
        .to_owned())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires network and downloads the RavenDB server"]
async fn downloads_starts_stores_restarts_and_stops() -> TestResult {
    let (server_dir, _server_temp) = server_directory();
    let data = TempDir::new("data");
    let options = ServerOptions::new()
        .server_directory(&server_dir)
        .data_directory(data.path().join("RavenDB"))
        .licensing(LicensingOptions::new().eula_accepted(true))
        // The download isn't part of the startup time, but a cold first start can be slow.
        .max_server_startup_time_duration(Duration::from_secs(120));

    let server = EmbeddedServer::start(options.clone()).await?;
    let url = server.url()?;
    assert!(url.starts_with("http://127.0.0.1:"), "{url}");
    assert!(!url.ends_with('/'), "{url}");
    assert!(server.executable().starts_with(&server_dir));
    let pid = server.server_process_id()?;
    let (exits, exited) = mpsc::channel::<ServerProcessExited>();
    server.on_process_exited(move |event| {
        let _ = exits.send(event.clone());
    });

    // The database is created on first use; the store is cached per database.
    let store = server.document_store("Embedded").await?;
    assert_eq!(store.urls(), std::slice::from_ref(&url));
    assert_eq!(store.database(), Some("Embedded"));
    assert!(store.conventions().disable_topology_cache());
    put(&store, "users/1", "Ayende").await?;
    assert_eq!(name_of(&store, "users/1").await?, "Ayende");
    let again = server.document_store("Embedded").await?;
    assert_eq!(again.identifier(), store.identifier());
    let names = store
        .maintenance()
        .server()
        .send(GetDatabaseNamesOperation::new(0, 100))
        .await?;
    assert!(names.iter().any(|n| n == "Embedded"), "{names:?}");

    // An existing database is fine, and a closed store is replaced.
    again.close().await;
    let reopened = server
        .document_store_with(DatabaseOptions::new("Embedded"))
        .await?;
    assert!(!reopened.is_closed());
    assert_eq!(name_of(&reopened, "users/1").await?, "Ayende");
    let error = server.document_store(" ").await.unwrap_err();
    assert!(matches!(error, Error::InvalidOptions(_)), "{error}");

    // A restart comes back on the same URL with the same data, and the store keeps working.
    server.restart().await?;
    assert_eq!(server.url()?, url);
    let restarted_pid = server.server_process_id()?;
    assert_ne!(restarted_pid, pid);
    let event = exited.recv_timeout(Duration::from_secs(10))?;
    assert_eq!(event.process_id, pid);
    assert_eq!(name_of(&reopened, "users/1").await?, "Ayende");

    // Stop shuts the server down gracefully and closes the stores it handed out.
    server.stop().await?;
    let event = exited.recv_timeout(Duration::from_secs(10))?;
    assert_eq!(event.process_id, restarted_pid);
    assert!(
        event.exit_status.is_some_and(|s| s.success()),
        "graceful shutdown: {event:?}"
    );
    assert!(reopened.is_closed());
    assert!(matches!(server.url(), Err(Error::Stopped)));
    assert!(matches!(
        server.document_store("Embedded").await,
        Err(Error::Stopped)
    ));
    server.stop().await?;

    // The cached server starts without a download; a server that can't start reports why.
    let failing = options
        .clone()
        .server_url("http://256.0.0.1:0")
        .download_url("http://127.0.0.1:9/never-used");
    let error = EmbeddedServer::start(failing).await.unwrap_err();
    let Error::Start(message) = &error else {
        panic!("expected a start error: {error}");
    };
    assert!(
        message.starts_with("Unable to start the RavenDB Server"),
        "{message}"
    );
    assert!(message.contains("Output:"), "{message}");

    // Dropping the last handle shuts the server down too.
    let dropped = EmbeddedServer::start(options).await?;
    let (exits, exited) = mpsc::channel::<ServerProcessExited>();
    dropped.on_process_exited(move |event| {
        let _ = exits.send(event.clone());
    });
    let pid = dropped.server_process_id()?;
    drop(dropped);
    let event = exited.recv_timeout(Duration::from_secs(10))?;
    assert_eq!(event.process_id, pid);
    Ok(())
}
