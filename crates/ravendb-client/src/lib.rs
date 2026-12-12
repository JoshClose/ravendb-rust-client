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
//! The API is async. The `blocking` cargo feature adds `ravendb_client::blocking`, the same
//! API with synchronous methods on a runtime the store owns (like `reqwest::blocking`).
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
//!
//! # Cargo features
//!
//! | Feature | Effect |
//! |---|---|
//! | `licensed-tests` | Test-only, with no effect on the library: compiles in this repository's integration tests that need a licensed RavenDB server (the docs samples have a feature of the same name) (`cargo test --workspace --features licensed-tests -- --include-ignored`). Without it they are left out, so the suite passes against an unlicensed server. |

#![cfg_attr(docsrs, feature(doc_cfg))]

#[cfg(feature = "blocking")]
#[cfg_attr(docsrs, doc(cfg(feature = "blocking")))]
pub mod blocking;
pub mod constants;
pub mod documents;
pub mod exceptions;
pub mod http;
pub mod prelude;
pub mod serde;
pub mod server_wide;
pub mod util;

pub use crate::documents::conventions::DocumentConventions;
pub use crate::documents::operations::time_series::TimeSeriesValues;
pub use crate::documents::session::{Doc, Document, DocumentSession};
pub use crate::documents::{DocumentStore, DocumentStoreBuilder};
pub use crate::exceptions::{Error, Result};
pub use crate::http::{Certificate, RavenCommand, RequestExecutor};
/// `#[derive(Document)]`: implements [`Document`] for a struct or enum. See the trait for
/// the attributes.
pub use ravendb_client_derive::Document;
/// `#[derive(TimeSeriesValues)]`: implements [`TimeSeriesValues`] for a struct whose `f64`
/// fields are the values of a time-series entry. See the trait for the attributes.
pub use ravendb_client_derive::TimeSeriesValues;

// Lets `#[derive(Document)]` (which names `::ravendb_client`) work inside this crate's tests.
extern crate self as ravendb_client;

/// Items the derive macros expand to. Not public API.
#[doc(hidden)]
pub mod __private {
    pub use crate::documents::session::IdentityField;
    pub use serde;
}

/// The `indexmap` crate, re-exported because index definitions keep their fields, maps and
/// configuration in insertion order (as C# sends them) with [`indexmap::IndexMap`] and
/// [`indexmap::IndexSet`]. Use this path to name them without depending on a matching version.
pub use indexmap;

/// The upstream `RavenDB.Client` version this crate is synced to.
///
/// Sent to the server in the `Raven-Client-Version` header. Updated by
/// `cargo xtask upstream bump`.
pub const RAVENDB_CLIENT_VERSION: &str = "6.2.24";
