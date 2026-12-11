//! [`TestDatabase`]: a database that exists for the length of one test.

use crate::error::{Error, Result};
use crate::server::{TestServer, http_client, send};
use std::fmt;
use std::time::{Duration, Instant};

const DELETE_TIMEOUT: Duration = Duration::from_secs(30);

/// A database created for one test by [`TestServer::create_database`].
///
/// Delete it explicitly with [`delete`](Self::delete) to see errors and to wait until it is
/// gone. Otherwise it is hard-deleted on a best-effort basis when dropped, which includes
/// unwinding from a failed assertion.
pub struct TestDatabase {
    server: TestServer,
    name: String,
    deleted: bool,
}

impl fmt::Debug for TestDatabase {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TestDatabase")
            .field("name", &self.name)
            .field("server", &self.server.url())
            .finish()
    }
}

impl TestDatabase {
    pub(crate) fn new(server: TestServer, name: String) -> Self {
        Self {
            server,
            name,
            deleted: false,
        }
    }

    /// The database name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The URL of the server the database lives on.
    pub fn server_url(&self) -> &str {
        self.server.url()
    }

    /// The server the database lives on.
    pub fn server(&self) -> &TestServer {
        &self.server
    }

    /// A `ravendb_client::DocumentStore` for the server with this database as its default
    /// database. Each call creates a new store; close it with `store.close().await` when the
    /// test is done with it.
    pub fn store(&self) -> Result<ravendb_client::DocumentStore> {
        Ok(self
            .server
            .store_builder()?
            .database(self.name())
            .initialize()?)
    }

    /// Hard-deletes the database (`DELETE /admin/databases` with `HardDelete: true`) and waits
    /// until the server no longer lists it.
    pub async fn delete(mut self) -> Result<()> {
        delete_database(self.server.http(), self.server.url(), &self.name).await?;
        let started = Instant::now();
        while self.server.database_exists(&self.name).await? {
            if started.elapsed() > DELETE_TIMEOUT {
                return Err(Error::Timeout(format!(
                    "database {} still exists {DELETE_TIMEOUT:?} after it was deleted",
                    self.name
                )));
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        self.deleted = true;
        Ok(())
    }
}

impl Drop for TestDatabase {
    fn drop(&mut self) {
        if self.deleted {
            return;
        }
        // `Drop` can't await, and the test's runtime may be shutting down, so delete from a
        // separate thread with its own runtime and wait for it.
        let url = self.server.url().to_owned();
        let tls = self.server.tls().cloned();
        let name = std::mem::take(&mut self.name);
        let worker = std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build();
            if let (Ok(runtime), Ok(http)) = (runtime, http_client(tls.as_ref())) {
                let _ = runtime.block_on(delete_database(&http, &url, &name));
            }
        });
        let _ = worker.join();
    }
}

/// Sends the hard-delete request. Deleting a database that doesn't exist succeeds.
async fn delete_database(http: &reqwest::Client, server_url: &str, name: &str) -> Result<()> {
    let url = format!("{server_url}/admin/databases");
    let raft_request_id = uuid::Uuid::new_v4().to_string();
    let body = serde_json::json!({
        "DatabaseNames": [name],
        "HardDelete": true,
        "FromNodes": null,
        "TimeToWaitForConfirmation": null,
    });
    let request = http
        .delete(&url)
        .query(&[("raft-request-id", raft_request_id.as_str())])
        .json(&body);
    send(request, "DELETE", &url).await?;
    Ok(())
}
