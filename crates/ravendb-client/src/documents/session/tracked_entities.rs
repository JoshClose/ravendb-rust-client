//! Port of `GetTrackedEntities` (`InMemoryDocumentSessionOperations.cs`) and `EntityInfo`.

/// Port of `EntityInfo`: an entity the session tracks, from
/// [`AdvancedSessionOperations::tracked_entities`](super::AdvancedSessionOperations::tracked_entities).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct EntityInfo {
    /// Port of `Id`.
    pub id: String,
    /// Port of `IsDeleted`: the entity is deleted in the session, or its id is known to be
    /// missing.
    pub is_deleted: bool,
}

use super::AdvancedSessionOperations;
use std::any::Any;
use std::collections::HashMap;

impl AdvancedSessionOperations {
    /// Port of `GetTrackedEntities`: the entities the session tracks, by id, and the ids it
    /// knows are deleted or missing (`is_deleted`; their ids are lowercase, as the session
    /// keeps them). Load an entity again (no request) for its [`Doc`](super::Doc) handle.
    pub fn tracked_entities(&self) -> HashMap<String, EntityInfo> {
        let mut tracked = HashMap::new();
        for info in self.documents_by_entity.values() {
            if info.id.is_empty()
                || !self.documents_by_id.contains_key(
                    &super::in_memory_document_session_operations::id_key(&info.id),
                )
            {
                continue;
            }
            tracked.insert(
                info.id.clone(),
                EntityInfo {
                    id: info.id.clone(),
                    is_deleted: self.is_deleted(&info.id),
                },
            );
        }
        for id in &self.known_missing_ids {
            if tracked
                .keys()
                .any(|tracked_id| tracked_id.eq_ignore_ascii_case(id))
            {
                continue;
            }
            tracked.insert(
                id.clone(),
                EntityInfo {
                    id: id.clone(),
                    is_deleted: true,
                },
            );
        }
        tracked
    }

    /// Port of `ExternalState`: values kept with the session for the caller's own use (by
    /// extensions or event handlers, for example); the session doesn't read them.
    pub fn external_state(&mut self) -> &mut HashMap<String, Box<dyn Any + Send + Sync>> {
        &mut self.external_state
    }
}
