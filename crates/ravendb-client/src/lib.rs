//! Unofficial Rust client for [RavenDB](https://ravendb.net), ported from the official
//! C# client (`RavenDB.Client`).
//!
//! This crate is not affiliated with RavenDB Ltd. It is in early development; see
//! `PLAN.md` in the repository for the roadmap.
//!
//! Modules mirror the C# namespaces: [`documents`] (`Raven.Client.Documents`), [`http`]
//! (`Raven.Client.Http`), [`server_wide`] (`Raven.Client.ServerWide`), [`exceptions`]
//! (`Raven.Client.Exceptions`). Everyday types are re-exported here and in [`prelude`].
//!
//! ```no_run
//! use ravendb_client::prelude::*;
//! use ravendb_client::documents::commands::{GetDocumentsCommand, PutDocumentCommand};
//!
//! # async fn demo() -> ravendb_client::Result<()> {
//! let store = DocumentStore::builder()
//!     .urls(["http://localhost:8080"])
//!     .database("Northwind")
//!     .initialize()?;
//! let executor = store.request_executor(None)?;
//!
//! let mut put = PutDocumentCommand::new("users/1", None, &serde_json::json!({ "Name": "John" }))?;
//! executor.execute(&mut put, None).await?;
//!
//! let mut get = GetDocumentsCommand::new("users/1");
//! executor.execute(&mut get, None).await?;
//! assert!(get.into_result().is_some());
//! # Ok(()) }
//! ```

pub mod constants;
pub mod documents;
pub mod exceptions;
pub mod http;
pub mod prelude;
pub mod serde;
pub mod server_wide;
pub mod util;

pub use crate::documents::conventions::DocumentConventions;
pub use crate::documents::{DocumentStore, DocumentStoreBuilder};
pub use crate::exceptions::{Error, Result};
pub use crate::http::{Certificate, RavenCommand, RequestExecutor};

/// The `indexmap` crate, re-exported because index definitions keep their fields, maps and
/// configuration in insertion order (as C# sends them) with [`indexmap::IndexMap`] and
/// [`indexmap::IndexSet`]. Use this path to name them without depending on a matching version.
pub use indexmap;

/// The upstream `RavenDB.Client` version this crate is synced to.
///
/// Sent to the server in the `Raven-Client-Version` header. Updated by
/// `cargo xtask upstream bump`.
pub const RAVENDB_CLIENT_VERSION: &str = "6.2.24";
