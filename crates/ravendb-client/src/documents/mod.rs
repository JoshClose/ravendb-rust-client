//! Port of `Raven.Client.Documents`: the document store and what it is built from.

pub mod commands;
pub mod conventions;
mod document_store;
pub mod identity;
pub mod operations;
pub mod session;

pub use document_store::{DocumentStore, DocumentStoreBuilder};
