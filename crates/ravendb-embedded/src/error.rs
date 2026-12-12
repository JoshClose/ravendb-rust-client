//! The error type of the embedded server.

use std::path::PathBuf;

/// A `Result` whose error type defaults to [`Error`].
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Everything that can go wrong while getting, starting or using the embedded server.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// RavenDB publishes no server package for this operating system and CPU.
    #[error(
        "RavenDB publishes no server package for {os}/{arch}; set ServerOptions::server_directory \
         to a server you installed yourself"
    )]
    UnsupportedPlatform {
        /// `std::env::consts::OS`.
        os: String,
        /// `std::env::consts::ARCH`.
        arch: String,
    },

    /// Downloading the server package failed.
    #[error("downloading the RavenDB server from {url} failed: {message}")]
    Download {
        /// The package URL.
        url: String,
        /// What went wrong.
        message: String,
    },

    /// The server package could not be unpacked.
    #[error("unpacking the RavenDB server package {}: {message}", archive.display())]
    Extract {
        /// The downloaded archive.
        archive: PathBuf,
        /// What went wrong.
        message: String,
    },

    /// A file system operation failed.
    #[error("{context}: {source}")]
    Io {
        /// What the crate was doing.
        context: String,
        /// The underlying error.
        #[source]
        source: std::io::Error,
    },

    /// The options are inconsistent or incomplete (C#'s `ArgumentException`s).
    #[error("invalid embedded server options: {0}")]
    InvalidOptions(String),

    /// The server process could not be started, exited during startup, or didn't report its
    /// URL in time. The message includes what it wrote to standard output and standard error.
    #[error("{0}")]
    Start(String),

    /// The server was stopped, so it has no URL and can't give out stores.
    #[error("the embedded RavenDB server was stopped")]
    Stopped,

    /// Creating a store or a database failed.
    #[error(transparent)]
    Client(#[from] ravendb_client::Error),
}

impl Error {
    pub(crate) fn io(context: impl Into<String>, source: std::io::Error) -> Self {
        Error::Io {
            context: context.into(),
            source,
        }
    }
}
