//! Runs a RavenDB server next to your program, for [`ravendb-client`](ravendb_client): a port
//! of the C# client's `Raven.Embedded` (unofficial).
//!
//! [`EmbeddedServer::start`] gets the official RavenDB server package for this platform,
//! starts it as a child process and waits until it listens; [`EmbeddedServer::document_store`]
//! gives a store for a database on it.
//!
//! ```no_run
//! use ravendb_embedded::{EmbeddedServer, LicensingOptions, ServerOptions};
//!
//! # async fn demo() -> ravendb_embedded::Result<()> {
//! let server = EmbeddedServer::start(
//!     ServerOptions::new()
//!         .data_directory("target/ravendb")
//!         .licensing(LicensingOptions::new().eula_accepted(true)),
//! )
//! .await?;
//! let store = server.document_store("Northwind").await?;
//! # let _ = store;
//! server.stop().await?;
//! # Ok(()) }
//! ```
//!
//! # Getting the server
//!
//! C# ships the server inside the `RavenDB.Embedded` NuGet package and runs it on the .NET
//! runtime it finds. This crate instead downloads the self-contained package RavenDB
//! publishes for each platform (the `.zip` or `.tar.bz2` the download links on ravendb.net
//! point to; see [`download_url`]) on first use, and runs its `Raven.Server` executable. No
//! .NET installation is needed.
//!
//! - The release is [`SERVER_VERSION`], the one this crate's release line is tested against;
//!   [`ServerOptions::server_version`] picks another.
//! - The package is unpacked into a directory per version and platform under the user's cache
//!   directory, and reused from there. [`ServerOptions::server_directory`] points elsewhere,
//!   for example at a server you unpacked or installed yourself (nothing is downloaded when
//!   the directory holds a server), and [`ServerOptions::download_url`] at a mirror.
//! - Packages exist for Windows (x64, x86, arm64), Linux (x64, arm64, 32-bit ARM) and macOS
//!   (x64, arm64).
//!
//! # Running the server
//!
//! The server runs with the settings C#'s `RavenServerRunner` gives it: no setup wizard, the
//! data and logs directories, the URL (`http://127.0.0.1:0` by default: a free port, which
//! the server reports when it starts), the licensing options and your extra command-line
//! arguments. It watches this process and exits when it does. Running the server means
//! accepting RavenDB's license agreement: set [`LicensingOptions::eula_accepted`].
//!
//! # Not ported
//!
//! `ServerOptions.FrameworkVersion`, `DotNetPath` and `RuntimeFrameworkVersionMatcher` choose
//! the .NET runtime that runs the NuGet package's server; the downloaded packages carry their
//! own runtime. The synchronous twins of the async methods are not ported (one async API).

#![warn(missing_docs)]

mod download;
mod error;
mod options;
mod process;
mod runner;
mod server;
mod server_version;

pub use download::download_url;
pub use error::{Error, Result};
pub use options::{DatabaseOptions, LicensingOptions, SecurityOptions, ServerOptions};
pub use process::ServerProcessExited;
pub use server::EmbeddedServer;
pub use server_version::SERVER_VERSION;
