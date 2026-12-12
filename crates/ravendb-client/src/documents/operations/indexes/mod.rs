//! Port of `Raven.Client.Documents.Operations.Indexes`: the index maintenance operations,
//! sent with [`MaintenanceOperationExecutor::send`](super::MaintenanceOperationExecutor::send).
//!
//! ```no_run
//! # async fn example(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
//! use ravendb_client::documents::indexes::IndexDefinition;
//! use ravendb_client::documents::operations::indexes::{
//!     GetIndexStatisticsOperation, PutIndexesOperation,
//! };
//!
//! let definition = IndexDefinition::builder("Users/ByName")
//!     .map("from u in docs.Users select new { u.Name }")
//!     .build()?;
//! store.maintenance().send(PutIndexesOperation::new([definition])).await?;
//! let stats = store
//!     .maintenance()
//!     .send(GetIndexStatisticsOperation::new("Users/ByName"))
//!     .await?;
//! println!("stale: {}", stats.is_stale);
//! # Ok(())
//! # }
//! ```
//!
//! Every C# operation is ported, one Rust module per group:
//!
//! | C# | Rust |
//! |---|---|
//! | `PutIndexesOperation` | [`PutIndexesOperation`] |
//! | `GetIndexOperation`, `GetIndexesOperation`, `GetIndexNamesOperation` | [`GetIndexOperation`], [`GetIndexesOperation`], [`GetIndexNamesOperation`] |
//! | `GetIndexStatisticsOperation`, `GetIndexesStatisticsOperation`, `GetIndexingStatusOperation`, `GetIndexPerformanceStatisticsOperation` | [`GetIndexStatisticsOperation`], [`GetIndexesStatisticsOperation`], [`GetIndexingStatusOperation`], [`GetIndexPerformanceStatisticsOperation`] |
//! | `GetIndexErrorsOperation`, `DeleteIndexErrorsOperation` | [`GetIndexErrorsOperation`], [`DeleteIndexErrorsOperation`] |
//! | `DeleteIndexOperation`, `ResetIndexOperation` | [`DeleteIndexOperation`], [`ResetIndexOperation`] |
//! | `EnableIndexOperation`, `DisableIndexOperation` | [`EnableIndexOperation`], [`DisableIndexOperation`] |
//! | `StartIndexOperation`, `StopIndexOperation`, `StartIndexingOperation`, `StopIndexingOperation` | [`StartIndexOperation`], [`StopIndexOperation`], [`StartIndexingOperation`], [`StopIndexingOperation`] |
//! | `SetIndexesLockOperation`, `SetIndexesPriorityOperation` (and their `Parameters`) | [`SetIndexesLockOperation`], [`SetIndexesPriorityOperation`] |
//! | `GetTermsOperation` | [`GetTermsOperation`] |
//! | `IndexHasChangedOperation` | [`IndexHasChangedOperation`] |
//!
//! Not ported: the internal constructors that pin a command to a node (use
//! [`MaintenanceOperationExecutor::for_node`](super::MaintenanceOperationExecutor::for_node))
//! and the internal `includeStats` flag of `GetIndexesStatisticsCommand`.

mod delete;
mod enable_disable;
mod errors;
mod get;
mod has_changed;
mod lock;
mod priority;
mod put;
mod reset;
mod start_stop;
mod statistics;
mod terms;

pub use delete::{DeleteIndexCommand, DeleteIndexOperation};
pub use enable_disable::{
    DisableIndexCommand, DisableIndexOperation, EnableIndexCommand, EnableIndexOperation,
};
pub use errors::{
    DeleteIndexErrorsCommand, DeleteIndexErrorsOperation, GetIndexErrorsCommand,
    GetIndexErrorsOperation,
};
pub use get::{
    GetIndexCommand, GetIndexNamesCommand, GetIndexNamesOperation, GetIndexOperation,
    GetIndexesCommand, GetIndexesOperation,
};
pub use has_changed::{IndexHasChangedCommand, IndexHasChangedOperation};
pub use lock::{SetIndexesLockCommand, SetIndexesLockOperation};
pub use priority::{SetIndexesPriorityCommand, SetIndexesPriorityOperation};
pub use put::{PutIndexesCommand, PutIndexesOperation};
pub use reset::{ResetIndexCommand, ResetIndexOperation};
pub use start_stop::{
    StartIndexCommand, StartIndexOperation, StartIndexingCommand, StartIndexingOperation,
    StopIndexCommand, StopIndexOperation, StopIndexingCommand, StopIndexingOperation,
};
pub use statistics::{
    GetIndexPerformanceStatisticsCommand, GetIndexPerformanceStatisticsOperation,
    GetIndexStatisticsCommand, GetIndexStatisticsOperation, GetIndexesStatisticsCommand,
    GetIndexesStatisticsOperation, GetIndexingStatusCommand, GetIndexingStatusOperation,
};
pub use terms::{GetTermsCommand, GetTermsOperation};

use crate::exceptions::{Error, Result};
use crate::util::escape_data_string;
use serde::Deserialize;
use serde::de::DeserializeOwned;

#[cfg(test)]
mod fixture_tests;

/// C#'s `url += "?"; foreach (name) url += "&name=…"`, only when there are names.
pub(crate) fn append_names(url: &mut String, names: &[String]) {
    if names.is_empty() {
        return;
    }
    url.push('?');
    for name in names {
        url.push_str("&name=");
        url.push_str(&escape_data_string(name));
    }
}

/// Reads an object response, failing with C#'s "Response is invalid." when there is none.
pub(crate) fn read<T: DeserializeOwned>(response: Option<&[u8]>, what: &str) -> Result<T> {
    let Some(response) = response else {
        return Err(Error::invalid_response());
    };
    serde_json::from_slice(response).map_err(|e| Error::deserialization(what, e))
}

/// The `{"Results":[…]}` envelope of most index responses.
#[derive(Deserialize)]
pub(crate) struct Results<T> {
    #[serde(rename = "Results")]
    pub(crate) results: Vec<T>,
}

/// Defines a command with no response body: `$method {url}/databases/{db}{path}`, with a
/// Raft id if `$raft`.
macro_rules! void_command {
    ($(#[$doc:meta])* $name:ident, $method:expr, raft = $raft:literal) => {
        $(#[$doc])*
        #[derive(Debug, Clone)]
        pub struct $name {
            path: String,
            raft_unique_request_id: Option<String>,
        }

        impl $name {
            pub(crate) fn new(path: String) -> Self {
                Self {
                    path,
                    raft_unique_request_id: $raft.then(crate::util::RaftIdGenerator::new_id),
                }
            }
        }

        impl crate::http::RavenCommand for $name {
            type Result = ();

            fn is_read_request(&self) -> bool {
                false
            }

            fn response_type(&self) -> crate::http::ResponseType {
                crate::http::ResponseType::Empty
            }

            fn create_request(
                &self,
                node: &crate::http::ServerNode,
            ) -> crate::exceptions::Result<crate::http::RavenRequest> {
                Ok(crate::http::RavenRequest::new(
                    $method,
                    format!("{}/databases/{}{}", node.url, node.database, self.path),
                ))
            }

            fn into_result(self) {}

            fn raft_unique_request_id(&self) -> Option<&str> {
                self.raft_unique_request_id.as_deref()
            }
        }
    };
}

pub(crate) use void_command;
