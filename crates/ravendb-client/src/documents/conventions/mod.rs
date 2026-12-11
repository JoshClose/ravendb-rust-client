//! Port of `Raven.Client.Documents.Conventions`.
//!
//! Owned by the conventions work (agent b): `document_conventions.rs` grows the remaining
//! conventions, `inflector.rs` ports `Inflector.cs` for collection names.

mod document_conventions;
mod inflector;

pub use document_conventions::{DocumentConventions, DocumentConventionsBuilder};
