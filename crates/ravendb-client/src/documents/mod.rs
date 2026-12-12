//! Port of `Raven.Client.Documents`: the document store and what it is built from.

mod aggressive_caching;
pub mod ai;
pub mod attachments;
pub mod bulk_insert;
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
mod raven_vector;
pub mod replication;
pub mod session;
pub mod smuggler;
mod starting_point_change_vector;
pub mod subscriptions;
pub mod time_series;

pub use aggressive_caching::{AggressiveCacheScope, AggressiveCachingGuard};
pub use document_store::{DocumentStore, DocumentStoreBuilder, RequestTimeoutGuard};
pub use events::EventRegistration;
pub use raven_vector::RavenVector;
pub use starting_point_change_vector::StartingPointChangeVector;
