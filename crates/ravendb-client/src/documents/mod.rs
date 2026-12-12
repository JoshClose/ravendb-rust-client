//! Port of `Raven.Client.Documents`: the document store and what it is built from.

mod aggressive_caching;
pub mod attachments;
pub mod changes;
pub mod commands;
pub mod conventions;
pub mod data_archival;
mod document_store;
mod events;
pub mod identity;
pub mod indexes;
pub mod operations;
pub mod queries;
pub mod session;
pub mod time_series;

pub use aggressive_caching::{AggressiveCacheScope, AggressiveCachingGuard};
pub use document_store::{DocumentStore, DocumentStoreBuilder, RequestTimeoutGuard};
pub use events::EventRegistration;
