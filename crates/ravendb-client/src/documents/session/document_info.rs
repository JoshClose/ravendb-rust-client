//! Port of `Raven.Client/Documents/Session/DocumentInfo.cs` and `ConcurrencyCheckMode.cs`.

use super::doc::Tracked;
use super::entity_to_json::UnknownFields;
use serde_json::{Map, Value};
use std::sync::Arc;

/// Port of `ConcurrencyCheckMode`: whether `save_changes` sends the change vector of an
/// entity, so the server rejects the write if the document changed meanwhile.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ConcurrencyCheckMode {
    /// `Auto`: check when the session's `optimistic_concurrency_mode` isn't `None`.
    #[default]
    Auto,
    /// `Forced`: always check, with the given change vector (or "must not exist" without
    /// one).
    Forced,
    /// `Disabled`: never check.
    Disabled,
}

/// Port of `DocumentInfo`: what the session knows about a tracked entity.
pub(crate) struct DocumentInfo {
    /// The document id; a prefix ending with `/` or `|` (or empty) until the server assigns
    /// one.
    pub(crate) id: String,
    pub(crate) change_vector: Option<String>,
    pub(crate) concurrency_check_mode: ConcurrencyCheckMode,
    pub(crate) ignore_changes: bool,
    /// The metadata as it will be saved.
    pub(crate) metadata: Map<String, Value>,
    /// Set when `metadata_for` hands out the metadata mutably (C#'s `MetadataInstance`
    /// with modifications).
    pub(crate) metadata_changed: bool,
    /// The document as last read from or written to the server (`None` for a new document,
    /// C#'s `IsNewDocument`).
    pub(crate) document: Option<Value>,
    /// Fields of the stored document the model doesn't have.
    pub(crate) unknown_fields: Option<UnknownFields>,
    pub(crate) entity: Arc<dyn Tracked>,
    /// In C#'s `DeletedEntities`.
    pub(crate) deleted: bool,
    /// A `save_changes` took the entity's dirty flag and hasn't finished (it failed, or its
    /// future was dropped): the entity still counts as possibly changed.
    pub(crate) pending_dirty: bool,
    /// Insertion order, so batches and events follow the order entities entered the
    /// session, as C#'s dictionaries do.
    pub(crate) seq: u64,
}

impl DocumentInfo {
    /// Whether the entity may differ from its snapshot without serializing it (always with
    /// full diff; with dirty flags only for new, borrowed-mutably or metadata-changed
    /// entities).
    pub(crate) fn may_have_changed(&self, dirty_flags: bool) -> bool {
        !dirty_flags
            || self.document.is_none()
            || self.metadata_changed
            || self.pending_dirty
            || self.entity.is_dirty()
    }
}
