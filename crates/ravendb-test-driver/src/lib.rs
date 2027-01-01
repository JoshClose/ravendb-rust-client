//! Test servers and per-test databases for applications using `ravendb-client`.
//!
//! This is an unofficial crate, not affiliated with RavenDB Ltd. It plays the role of the
//! official `RavenDB.TestDriver` package: it gives each test process one RavenDB server and
//! each test its own database. Where C#'s driver runs the server through `Raven.Embedded`,
//! this crate starts it in Docker or attaches to a running one.
//!
//! # Two ways in
//!
//! [`database`] is the quickest: a fresh, empty database on the shared server, deleted when
//! the handle is dropped.
//!
//! ```no_run
//! #[tokio::test]
//! #[ignore = "requires a RavenDB server"]
//! async fn stores_a_document() -> Result<(), Box<dyn std::error::Error>> {
//!     // Starts (or attaches to) the server shared by every test in this process, and
//!     // creates a database with a unique name.
//!     let db = ravendb_test_driver::database().await?;
//!     println!("testing against {} at {}", db.name(), db.server_url());
//!
//!     // A ravendb_client::DocumentStore with this database as its default.
//!     let store = db.store()?;
//!     // ... use the store ...
//!     store.close().await;
//!
//!     // Optional: dropping `db` also deletes it, even when the test panics.
//!     db.delete().await?;
//!     Ok(())
//! }
//! # fn main() {}
//! ```
//!
//! [`TestDriver`] is the port of C#'s `RavenTestDriver`: a database prefix, conventions and
//! hooks that run for every store (`PreInitialize`, `PreConfigureDatabase`, `SetupDatabase`),
//! a dump to import, and [`wait_for_indexing`].
//!
//! ```no_run
//! use ravendb_test_driver::TestDriver;
//!
//! fn driver() -> TestDriver {
//!     TestDriver::new()
//!         .database_prefix("users")
//!         .conventions(|c| c.max_number_of_requests_per_session(100))
//!         .setup_database(|store| async move {
//!             // Deploy indexes, seed documents ...
//!             let _ = store;
//!             Ok(())
//!         })
//! }
//!
//! #[tokio::test]
//! #[ignore = "requires a RavenDB server"]
//! async fn queries_users() -> Result<(), Box<dyn std::error::Error>> {
//!     let store = driver().document_store().await?; // derefs to DocumentStore
//!     // ... store documents ...
//!     store.wait_for_indexing(None).await?;
//!     // ... query ...
//!     Ok(()) // dropping `store` deletes its database
//! }
//! # fn main() {}
//! ```
//!
//! Database creation is throttled per process (four at a time) and retried when the server
//! answers `408`, which a freshly started server does when dozens of tests create databases
//! at once.
//!
//! # Where the server comes from
//!
//! [`TestServer::shared`] decides once per process, from the options given to
//! [`configure_server`] (C#'s `ConfigureServer`), else from [`TestServerOptions::default`],
//! which reads the environment:
//!
//! - If `RAVENDB_TEST_URL` is set, it uses that server, such as one started with
//!   `cargo xtask test-server up` or a CI service container.
//! - Otherwise it starts a Docker container from `RAVENDB_TEST_IMAGE`, or from
//!   [`DEFAULT_IMAGE`] (the server release this crate is synced to), publishes it on a free
//!   port of `127.0.0.1`, and waits until `GET /setup/alive` and `GET /databases` succeed.
//!   An image Docker doesn't have yet is pulled first, up to four times when the registry
//!   can't be reached or refuses the pull.
//!
//! The container runs an unsecured server configured through these environment variables
//! (the ports are the free ports chosen on the host; the server listens on the same ports
//! inside the container, so the URLs it reports in its topology work from the host):
//!
//! | Variable | Value |
//! |---|---|
//! | `RAVEN_Setup_Mode` | `None` |
//! | `RAVEN_License_Eula_Accepted` | `true` |
//! | `RAVEN_Security_UnsecuredAccessAllowed` | `PublicNetwork` |
//! | `RAVEN_ServerUrl` | `http://0.0.0.0:<port>` |
//! | `RAVEN_PublicServerUrl` | `http://127.0.0.1:<port>` |
//! | `RAVEN_ServerUrl_Tcp` | `tcp://0.0.0.0:<tcp port>` |
//! | `RAVEN_PublicServerUrl_Tcp` | `tcp://127.0.0.1:<tcp port>` |
//! | `RAVEN_License` | the license from [`TestServerOptions`], when there is one |
//! | `RAVEN_<setting>` | each [`TestServerOptions::setting`], with `.` in the key written as `_` |
//!
//! Containers also get `--add-host=host.docker.internal:host-gateway`, so the server reaches
//! the host, and services the test process runs there (such as a fake AI model), at
//! `host.docker.internal` on Linux as on Docker Desktop.
//!
//! [`TestServer::start`] starts a dedicated server the same way, for tests that need one to
//! themselves, and [`TestServer::start_with`] takes the options.
//!
//! # Clusters
//!
//! [`cluster`] gives a test the process's three-node cluster ([`TestCluster`], nodes `A`, `B`
//! and `C`), started on first use from the same image, with an exclusive lease while the
//! handle lives. A cluster needs a license: without `RAVEN_License` or
//! `RAVENDB_TEST_LICENSE_FILE`, [`cluster`] prints a note and returns `Ok(None)`, and the test
//! returns early.
//!
//! ```no_run
//! #[tokio::test]
//! #[ignore = "requires a RavenDB server"]
//! async fn survives_a_node_going_down() -> Result<(), Box<dyn std::error::Error>> {
//!     let Some(cluster) = ravendb_test_driver::cluster().await? else {
//!         return Ok(());
//!     };
//!     let db = cluster.create_database().await?; // replicated to all three nodes
//!     let store = db.store()?;
//!     cluster.stop_node("A").await?;
//!     // ... the store fails over to B or C ...
//!     store.close().await;
//!     Ok(())
//! }
//! # fn main() {}
//! ```
//!
//! # Cleanup
//!
//! The driver uses the `docker` CLI. Every container it starts is labelled
//! `ravendb-rust-test=true` and `ravendb-rust-test.session=<id>`. Before starting the first
//! one, it starts the Testcontainers reaper ([Ryuk](https://github.com/testcontainers/moby-ryuk),
//! image `testcontainers/ryuk`) and holds a connection to it. When the test process ends, in
//! any way, including panics, aborts and being killed, the connection closes and the reaper
//! removes the process's containers about ten seconds later. Dedicated servers are also removed
//! as soon as their last [`TestServer`] handle is dropped.
//!
//! Set `RAVENDB_TEST_REAPER=off` where the reaper can't run (it needs the Docker socket). The
//! containers are then left behind; `cargo xtask test-server down --all` removes them.
//!
//! # Environment variables
//!
//! | Variable | Effect |
//! |---|---|
//! | `RAVENDB_TEST_URL` | Use this server (for example `http://127.0.0.1:8080`) instead of Docker |
//! | `RAVENDB_TEST_IMAGE` | Start this image instead of [`DEFAULT_IMAGE`] |
//! | `RAVEN_License` | A RavenDB license (JSON), passed to containers the driver starts |
//! | `RAVENDB_TEST_LICENSE_FILE` | A file with the license JSON, used when `RAVEN_License` is unset; a missing file means no license |
//! | `RAVENDB_TEST_CLIENT_CERT` | For an `https` `RAVENDB_TEST_URL`: a PEM file with the client certificate and key |
//! | `RAVENDB_TEST_CA_CERT` | For an `https` `RAVENDB_TEST_URL`: a PEM file with the CA certificate to trust |
//! | `RAVENDB_TEST_REAPER` | `off` disables the reaper |
//!
//! # Conventions for tests in this repository
//!
//! - A test that needs a server is marked `#[ignore = "requires a RavenDB server"]`, so a plain
//!   `cargo test` runs only unit tests and needs no Docker.
//! - Run everything with `cargo test --workspace -- --include-ignored`. CI's integration job does
//!   exactly that, with `RAVENDB_TEST_URL` pointing at a service container.
//! - Locally, either let the driver start a container, or run `cargo xtask test-server up`
//!   once; it prints the `RAVENDB_TEST_URL=…` line to export.
//! - Each test creates its own database and never relies on another test's data.

#![warn(missing_docs)]

mod cluster;
mod database;
mod default_image;
mod docker;
mod driver;
mod error;
mod server;
mod tls;

pub use cluster::{CLUSTER_TAGS, TestCluster};
pub use database::TestDatabase;
pub use default_image::DEFAULT_IMAGE;
pub use driver::{
    DEFAULT_WAIT_FOR_INDEXING_TIMEOUT, DocumentStoreOptions, TestDocumentStore, TestDriver,
    wait_for_indexing,
};
pub use error::{Error, HookError, Result};
pub use server::{
    IMAGE_ENV, LICENSE_ENV, LICENSE_FILE_ENV, ServerOptions, ServerVersion, TestServer,
    TestServerOptions, URL_ENV, configure_server,
};
pub use tls::{CA_CERT_ENV, CLIENT_CERT_ENV, TlsOptions};

/// Creates a database with a unique name on the shared server.
///
/// Shorthand for `TestServer::shared().await?.create_database().await`. A test process
/// creates at most four databases at a time, and a creation the server answers with `408`
/// is retried (see [`TestServer::create_database_named`]).
pub async fn database() -> Result<TestDatabase> {
    TestServer::shared().await?.create_database().await
}

/// The process's three-node test cluster, leased to the caller until the handle is dropped.
/// `Ok(None)` (after a note on standard error) when no license is configured.
///
/// Shorthand for [`TestCluster::shared`].
pub async fn cluster() -> Result<Option<TestCluster>> {
    TestCluster::shared().await
}
