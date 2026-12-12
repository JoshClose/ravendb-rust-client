//! The error type of the test driver.

use std::time::Duration;

/// A `Result` whose error type defaults to [`Error`].
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// The error a [`TestDriver`](crate::TestDriver) setup hook returns: any error, so `?` works on
/// `ravendb_client` calls and on the application's own.
pub type HookError = Box<dyn std::error::Error + Send + Sync>;

/// Everything that can go wrong while starting a test server or managing test databases.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// Running the `docker` CLI failed, or it reported an error.
    #[error("{0}")]
    Docker(String),

    /// The server did not answer its readiness probe in time, or its container exited.
    #[error("the RavenDB server at {url} did not become ready within {timeout:?}: {reason}{logs}")]
    NotReady {
        /// The server URL that was probed.
        url: String,
        /// How long the driver waited.
        timeout: Duration,
        /// What was observed last.
        reason: String,
        /// The tail of the container's log, if the driver started the container.
        logs: String,
    },

    /// An HTTP request could not be sent or its response could not be read.
    #[error("HTTP request to {url} failed: {source}")]
    Http {
        /// The request URL.
        url: String,
        /// The underlying error.
        #[source]
        source: reqwest::Error,
    },

    /// The server answered with an error status.
    #[error("RavenDB answered {method} {url} with {status}: {message}")]
    Server {
        /// The request method.
        method: String,
        /// The request URL.
        url: String,
        /// The HTTP status code.
        status: u16,
        /// The server-side exception type, such as `Raven.Client.Exceptions.ConcurrencyException`.
        type_name: Option<String>,
        /// The server's error message, or the raw response body.
        message: String,
    },

    /// A configuration value, such as `RAVENDB_TEST_URL`, is invalid.
    #[error("invalid configuration: {0}")]
    Config(String),

    /// An operation did not finish in time.
    #[error("timed out: {0}")]
    Timeout(String),

    /// The per-process shared server could not be started or reached. The first failure is
    /// remembered, so every test in the process fails fast with the same message.
    #[error("the shared RavenDB test server is unavailable: {0}")]
    SharedServer(String),

    /// Creating a `ravendb_client::DocumentStore` failed, or a request the driver sent through
    /// one (importing a dump, waiting for indexing).
    #[error(transparent)]
    Client(#[from] ravendb_client::Error),

    /// The [`setup_database`](crate::TestDriver::setup_database) hook failed.
    #[error("the setup_database hook failed: {0}")]
    Setup(#[source] HookError),
}
