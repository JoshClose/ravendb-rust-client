//! The blocking forms of [`crate::documents`]: the store, sessions and queries, operations,
//! the Changes API, subscriptions, bulk insert, indexes, time-series and AI agent helpers.

mod aggressive_caching;
pub mod ai;
pub mod bulk_insert;
pub mod changes;
mod document_store;
pub mod indexes;
pub mod operations;
pub mod session;
pub mod subscriptions;
pub mod time_series;

pub use aggressive_caching::AggressiveCacheScope;
pub use document_store::{DocumentStore, DocumentStoreBuilder};
