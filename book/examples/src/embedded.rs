//! Samples for `book/src/embedded.md`.

// ANCHOR: start
use ravendb_client::DocumentStore;
use ravendb_embedded::{EmbeddedServer, LicensingOptions, ServerOptions};
use std::path::Path;

/// Starts a RavenDB server that keeps its data in `data`, and returns a store for the
/// `Notes` database on it (created if needed).
pub async fn start_local_database(
    data: &Path,
) -> ravendb_embedded::Result<(EmbeddedServer, DocumentStore)> {
    let options = ServerOptions::new()
        .data_directory(data)
        // Running the server means accepting RavenDB's license agreement.
        .licensing(LicensingOptions::new().eula_accepted(true));
    // The first start downloads the server package for this platform and caches it.
    let server = EmbeddedServer::start(options).await?;
    let store = server.document_store("Notes").await?;
    Ok((server, store))
}
// ANCHOR_END: start

// ANCHOR: options
use std::time::Duration;

/// Options for a server that uses a license, listens on a fixed port, and runs from a
/// server directory the application ships with (nothing is downloaded when it holds a server).
pub fn shipped_server_options(server_directory: &Path, license_file: &Path) -> ServerOptions {
    ServerOptions::new()
        .server_directory(server_directory)
        .server_url("http://127.0.0.1:8080")
        .licensing(
            LicensingOptions::new()
                .license_path(license_file)
                .eula_accepted(true)
                .throw_on_invalid_or_missing_license(true),
        )
        .command_line_arg("--Indexing.MapBatchSize=128")
        .max_server_startup_time_duration(Duration::from_secs(120))
        .graceful_shutdown_timeout(Duration::from_secs(10))
}
// ANCHOR_END: options

// ANCHOR: lifecycle
/// Reports when the server process exits, then stops it at the end.
pub async fn run_until_done(server: &EmbeddedServer) -> ravendb_embedded::Result<()> {
    server.on_process_exited(|exited| {
        eprintln!(
            "RavenDB (process {}) exited: {:?}",
            exited.process_id, exited.exit_status
        );
    });
    println!("Studio: {}/studio/index.html", server.url()?);
    // ... the application runs ...
    server.stop().await
}
// ANCHOR_END: lifecycle

#[cfg(test)]
mod tests {
    use super::*;
    use ravendb_client::RavenCommand;
    use ravendb_client::documents::commands::{GetDocumentsCommand, PutDocumentCommand};
    use serde_json::json;

    #[test]
    fn options_build_without_a_server() {
        let options = shipped_server_options(Path::new("ravendb"), Path::new("license.json"));
        assert!(options.security().is_none());
    }

    /// Runs the samples against a downloaded server. `RAVENDB_EMBEDDED_SERVER_DIR` keeps the
    /// unpacked server between runs; otherwise it goes to a temporary directory.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "requires network and downloads the RavenDB server"]
    async fn starts_a_local_database() -> Result<(), Box<dyn std::error::Error>> {
        let root =
            std::env::temp_dir().join(format!("ravendb-book-embedded-{}", std::process::id()));
        let data = root.join("data");
        let options = ServerOptions::new()
            .data_directory(&data)
            .licensing(LicensingOptions::new().eula_accepted(true));
        let options = match std::env::var_os("RAVENDB_EMBEDDED_SERVER_DIR") {
            Some(dir) if !dir.is_empty() => options.server_directory(dir),
            _ => options.server_directory(root.join("server")),
        };
        // `start_local_database` with a test-local server directory.
        let server = EmbeddedServer::start(options).await?;
        let store = server.document_store("Notes").await?;

        let note = json!({ "Text": "Hello", "@metadata": { "@collection": "Notes" } });
        let executor = store.request_executor(None)?;
        executor
            .execute(&mut PutDocumentCommand::new("notes/1", None, &note)?, None)
            .await?;
        let mut get = GetDocumentsCommand::new("notes/1");
        executor.execute(&mut get, None).await?;
        assert_eq!(get.into_result().unwrap().results[0]["Text"], "Hello");

        run_until_done(&server).await?;
        for _ in 0..50 {
            if std::fs::remove_dir_all(&root).is_ok() || !root.exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        Ok(())
    }
}
