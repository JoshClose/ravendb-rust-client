//! Port of `InMemoryDocumentSessionOperations.RegisterExternalLoadedIntoTheSession` and of
//! `RegisterIncludes(includes, registerMissingIds: true)`: how a subscription batch puts its
//! documents into a session opened from the batch (`SubscriptionBatch.LoadDataToSession`).

use super::AdvancedSessionOperations;
use super::doc::Doc;
use super::document::Document;
use super::document_info::{ConcurrencyCheckMode, DocumentInfo};
use super::entity_to_json::{is_conflict, metadata_of};
use super::in_memory_document_session_operations::id_key;
use crate::constants::documents::metadata;
use crate::exceptions::{Error, Result};
use serde_json::{Map, Value};

impl AdvancedSessionOperations {
    /// Port of `RegisterExternalLoadedIntoTheSession`: tracks `doc` (loaded outside the
    /// session, from the server's `document`) as if the session had loaded it, so changes to
    /// it are saved by `save_changes`.
    pub(crate) fn register_external_loaded_into_the_session<T: Document>(
        &mut self,
        id: &str,
        doc: &Doc<T>,
        document: &Value,
    ) -> Result<()> {
        if self.no_tracking {
            return Ok(());
        }
        let key = id_key(id);
        if let Some(&entity_key) = self.documents_by_id.get(&key) {
            if entity_key == doc.key() {
                return Ok(());
            }
            return Err(Error::invalid_operation(format!(
                "The document {id} is already in the session with a different entity instance"
            )));
        }
        if let Some(existing) = self.documents_by_entity.get(&doc.key()) {
            if existing.id.eq_ignore_ascii_case(id) {
                return Ok(());
            }
            return Err(Error::invalid_operation(format!(
                "Attempted to load an entity with id {id}, but the entity instance already exists in the session with id: {}",
                existing.id
            )));
        }
        let metadata = metadata_of(document);
        let change_vector = metadata
            .get(metadata::CHANGE_VECTOR)
            .and_then(Value::as_str)
            .map(str::to_owned);
        let unknown_fields = {
            let entity = doc.read();
            self.unknown_fields_of(document, &*entity)?
        };
        let seq = self.next_seq();
        let info = DocumentInfo {
            id: id.to_owned(),
            change_vector: change_vector.clone(),
            concurrency_check_mode: ConcurrencyCheckMode::Auto,
            ignore_changes: false,
            metadata,
            metadata_changed: false,
            document: Some(document.clone()),
            unknown_fields,
            entity: doc.cell().clone(),
            deleted: false,
            pending_dirty: false,
            seq,
        };
        self.documents_by_entity.insert(doc.key(), info);
        self.documents_by_id.insert(key.clone(), doc.key());
        self.included_documents_by_id.remove(&key);
        // 7.2: a session with `WritesAndReads` checks the batch's documents too.
        self.tracked_entities_holder
            .try_add(id, change_vector.as_deref());
        Ok(())
    }

    /// Port of `RegisterIncludes(includes, registerMissingIds: true)`: keeps the included
    /// documents until they are loaded, and remembers the ids the server found missing.
    pub(crate) fn register_includes_and_missing(&mut self, includes: &Map<String, Value>) {
        if self.no_tracking {
            return;
        }
        for (id, document) in includes {
            if document.is_null() {
                self.register_missing(id);
            }
        }
        let present: Map<String, Value> = includes
            .iter()
            .filter(|(_, document)| !document.is_null() && !is_conflict(document))
            .map(|(id, document)| (id.clone(), document.clone()))
            .collect();
        self.register_includes(&present);
    }
}
