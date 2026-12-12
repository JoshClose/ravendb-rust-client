//! Port of `Raven.Client.Documents.Conventions`: [`DocumentConventions`], collection names
//! (with a port of `Inflector.cs`) and the hooks for document ids and type names.

pub(crate) mod casing;
mod collection_name;
mod document_conventions;
mod entity;
mod inflector;
mod session_patch_behavior;

pub use document_conventions::{DocumentConventions, DocumentConventionsBuilder};
pub use entity::{EntityRef, EntityType};
pub use session_patch_behavior::SessionPatchBehavior;
