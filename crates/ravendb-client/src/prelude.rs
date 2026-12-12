//! The types most programs need: `use ravendb_client::prelude::*;`.

pub use crate::documents::DocumentStore;
pub use crate::documents::conventions::DocumentConventions;
pub use crate::documents::indexes::IndexCreationTask;
pub use crate::documents::operations::{MaintenanceOperation, Operation};
pub use crate::documents::session::{
    AdvancedSessionOperations, Doc, Document, DocumentSession, SessionOptions,
};
pub use crate::exceptions::{Error, Result};
pub use crate::http::{Certificate, RavenCommand, RequestExecutor};
pub use crate::server_wide::operations::ServerOperation;
pub use ravendb_client_derive::Document;
