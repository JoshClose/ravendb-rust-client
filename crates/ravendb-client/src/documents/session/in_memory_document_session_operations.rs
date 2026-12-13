//! Port of `Raven.Client/Documents/Session/InMemoryDocumentSessionOperations.cs` and
//! `DocumentsById.cs`: the unit of work behind [`DocumentSession`](super::DocumentSession).
//! The C# class holds the session's state and is the base of `AsyncDocumentSession`; here the
//! state is [`AdvancedSessionOperations`] (what `session.advanced()` returns, as C#'s
//! `Advanced` returns the session itself) and this file its internal methods.
//!
//! Every method in this file is synchronous: the async methods of the session do their
//! entity work here, before and after their single request, so no entity is locked across an
//! `.await` (ADR-0001).

use super::blittable_operation::{ChangesById, entity_changed};
use super::doc::{Cell, Doc, EntityKey};
use super::document::{Document, DocumentDescriptor, entity_type_of};
use super::document_info::{ConcurrencyCheckMode, DocumentInfo};
use super::documents_changes::{ChangeType, DocumentsChanges};
use super::entity_to_json::{
    UnknownFields, deserialize_entity, id_and_change_vector, is_conflict, metadata_of,
    to_document_body, with_metadata,
};
use super::events::{
    AfterConversionToDocumentEvent, AfterConversionToEntityEvent, AfterSaveChangesEvent,
    BeforeConversionToDocumentEvent, BeforeConversionToEntityEvent, BeforeDeleteEvent,
    BeforeStoreEvent, SessionEvents,
};
use super::includes_util;
use super::{
    AdvancedSessionOperations, ForceRevisionStrategy, OptimisticConcurrencyMode, TransactionMode,
};
use crate::constants::documents::metadata;
use crate::documents::commands::batches::{
    BatchPatchCommandData, CommandData, CommandType, CountersBatchCommandData, DeleteCommandData,
    ForceRevisionCommandData, IncrementalTimeSeriesBatchCommandData, JsonPatchCommandData,
    PatchCommandData, PutCommandData, TimeSeriesBatchCommandData,
};
use crate::documents::conventions::{ChangeTracking, DocumentConventions, EntityRef};
use crate::documents::operations::attachments::AttachmentContent;
use crate::exceptions::{Error, Result};
use crate::util::client_change_vector_utils::cluster_transaction_index;
use serde_json::value::RawValue;
use serde_json::{Map, Value};
use std::any::Any;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::Arc;

/// C# compares ids with `StringComparer.OrdinalIgnoreCase`; the session's maps are keyed by
/// the lower-cased id.
pub(crate) fn id_key(id: &str) -> String {
    id.to_lowercase()
}

/// Port of the key of `DeferredCommandsDictionary`: `(id, type, name)`.
pub(crate) type DeferredKey = (String, CommandType, Option<String>);

/// A command passed to `defer`. Patches keep their concrete type so later patches of the
/// same document join them, counters and time-series commands so later operations on the
/// same document join them (C#'s `SessionTimeSeriesBase`); they, JSON patches and deletes
/// are copied into each batch. Anything else is shared with the batch, so it survives a
/// failed `save_changes`.
#[derive(Debug)]
pub(crate) enum DeferredCommand {
    Patch(PatchCommandData),
    JsonPatch(JsonPatchCommandData),
    Delete(DeleteCommandData),
    BatchPatch(Arc<BatchPatchCommandData>),
    /// Kept typed so the session's counters can add operations to it (C# casts the
    /// `DeferredCommandsDictionary` entry to `CountersBatchCommandData`).
    Counters(CountersBatchCommandData),
    TimeSeries(TimeSeriesBatchCommandData),
    IncrementalTimeSeries(IncrementalTimeSeriesBatchCommandData),
    Other(Arc<dyn CommandData>),
}

impl DeferredCommand {
    /// Keeps patches and deletes typed; anything else is shared.
    pub(crate) fn new<C: CommandData + 'static>(command: C) -> Self {
        let mut slot = Some(command);
        let any: &mut dyn Any = &mut slot;
        if let Some(patch) = any
            .downcast_mut::<Option<PatchCommandData>>()
            .and_then(Option::take)
        {
            return DeferredCommand::Patch(patch);
        }
        if let Some(patch) = any
            .downcast_mut::<Option<JsonPatchCommandData>>()
            .and_then(Option::take)
        {
            return DeferredCommand::JsonPatch(patch);
        }
        if let Some(delete) = any
            .downcast_mut::<Option<DeleteCommandData>>()
            .and_then(Option::take)
        {
            return DeferredCommand::Delete(delete);
        }
        if let Some(patch) = any
            .downcast_mut::<Option<BatchPatchCommandData>>()
            .and_then(Option::take)
        {
            return DeferredCommand::BatchPatch(Arc::new(patch));
        }
        if let Some(counters) = any
            .downcast_mut::<Option<CountersBatchCommandData>>()
            .and_then(Option::take)
        {
            return DeferredCommand::Counters(counters);
        }
        if let Some(time_series) = any
            .downcast_mut::<Option<TimeSeriesBatchCommandData>>()
            .and_then(Option::take)
        {
            return DeferredCommand::TimeSeries(time_series);
        }
        if let Some(time_series) = any
            .downcast_mut::<Option<IncrementalTimeSeriesBatchCommandData>>()
            .and_then(Option::take)
        {
            return DeferredCommand::IncrementalTimeSeries(time_series);
        }
        match slot {
            Some(command) => DeferredCommand::Other(Arc::new(command)),
            // Unreachable: the downcasts above only take the value when they return.
            None => DeferredCommand::Other(Arc::new(EmptyCommand)),
        }
    }

    /// Port of the `OnBeforeSaveChanges` call of `PrepareForSaveChanges`, on the session's
    /// own copy of the command (the one C# mutates).
    fn on_before_save_changes(&mut self, session: &AdvancedSessionOperations) -> Result<()> {
        match self {
            DeferredCommand::Patch(command) => command.on_before_save_changes(session),
            DeferredCommand::JsonPatch(command) => command.on_before_save_changes(session),
            DeferredCommand::Delete(command) => command.on_before_save_changes(session),
            // C#: "this command does not update session state after SaveChanges call!"
            DeferredCommand::BatchPatch(_) => Ok(()),
            DeferredCommand::Counters(command) => command.on_before_save_changes(session),
            DeferredCommand::TimeSeries(command) => command.on_before_save_changes(session),
            DeferredCommand::IncrementalTimeSeries(command) => {
                command.on_before_save_changes(session)
            }
            // A batch holds the other reference only while its `save_changes` runs, and
            // that call borrows the session, so here the session's reference is the only
            // one.
            DeferredCommand::Other(command) => match Arc::get_mut(command) {
                Some(command) => command.on_before_save_changes(session),
                None => Err(Error::invalid_operation(
                    "A deferred command is still used by an earlier save_changes",
                )),
            },
        }
    }

    /// The batch's copy of the command, after its `OnBeforeSaveChanges`.
    fn for_batch(&self) -> Box<dyn CommandData> {
        match self {
            DeferredCommand::Patch(command) => Box::new(command.clone()),
            DeferredCommand::JsonPatch(command) => Box::new(command.clone()),
            DeferredCommand::Delete(command) => Box::new(command.clone()),
            DeferredCommand::BatchPatch(command) => {
                let command: Arc<dyn CommandData> = command.clone();
                Box::new(SharedCommand(command))
            }
            DeferredCommand::Counters(command) => Box::new(command.clone()),
            DeferredCommand::TimeSeries(command) => Box::new(command.clone()),
            DeferredCommand::IncrementalTimeSeries(command) => Box::new(command.clone()),
            DeferredCommand::Other(command) => Box::new(SharedCommand(Arc::clone(command))),
        }
    }

    pub(crate) fn command(&self) -> &dyn CommandData {
        match self {
            DeferredCommand::Patch(command) => command,
            DeferredCommand::JsonPatch(command) => command,
            DeferredCommand::Delete(command) => command,
            DeferredCommand::BatchPatch(command) => &**command,
            DeferredCommand::Counters(command) => command,
            DeferredCommand::TimeSeries(command) => command,
            DeferredCommand::IncrementalTimeSeries(command) => command,
            DeferredCommand::Other(command) => &**command,
        }
    }
}

/// Placeholder for an impossible state of [`DeferredCommand::new`].
#[derive(Debug)]
struct EmptyCommand;

impl CommandData for EmptyCommand {
    fn id(&self) -> Option<&str> {
        None
    }

    fn command_type(&self) -> CommandType {
        CommandType::None
    }

    fn to_json(&self, _conventions: &DocumentConventions) -> Result<Box<RawValue>> {
        Err(Error::invalid_operation("empty command"))
    }
}

/// A deferred command shared between the session and a batch, so it survives a failed
/// `save_changes`. The session ran its `OnBeforeSaveChanges` before sharing it.
#[derive(Debug)]
struct SharedCommand(Arc<dyn CommandData>);

impl CommandData for SharedCommand {
    fn id(&self) -> Option<&str> {
        self.0.id()
    }

    fn name(&self) -> Option<&str> {
        self.0.name()
    }

    fn change_vector(&self) -> Option<&str> {
        self.0.change_vector()
    }

    fn command_type(&self) -> CommandType {
        self.0.command_type()
    }

    fn to_json(&self, conventions: &DocumentConventions) -> Result<Box<RawValue>> {
        self.0.to_json(conventions)
    }

    fn attachment_content(&self) -> Option<&AttachmentContent> {
        self.0.attachment_content()
    }
}

/// What a session command of a batch stands for, so its result can be applied.
#[derive(Debug, Clone, Copy)]
pub(crate) enum CommandSlot {
    Put(EntityKey),
    Delete,
    Other,
}

/// Port of `SaveChangesData` and its `ActionsToRunOnSuccess`.
pub(crate) struct SaveChangesData {
    pub(crate) session_commands: Vec<Box<dyn CommandData>>,
    pub(crate) slots: Vec<CommandSlot>,
    pub(crate) deferred_commands: Vec<Box<dyn CommandData>>,
    documents_by_id_to_remove: Vec<String>,
    documents_by_entity_to_remove: Vec<EntityKey>,
    document_infos_to_update: Vec<(EntityKey, Value)>,
    /// Entities whose dirty flag was taken; restored if the batch fails.
    taken: Vec<EntityKey>,
    /// Port of `IdsAlreadyCheckedForConcurrency` (7.2), by [`id_key`]: session puts and
    /// deletes that carry a change vector, which the tracked-changes check leaves out.
    ids_already_checked_for_concurrency: HashSet<String>,
}

impl SaveChangesData {
    fn new() -> Self {
        Self {
            session_commands: Vec::new(),
            slots: Vec::new(),
            deferred_commands: Vec::new(),
            documents_by_id_to_remove: Vec::new(),
            documents_by_entity_to_remove: Vec::new(),
            document_infos_to_update: Vec::new(),
            taken: Vec::new(),
            ids_already_checked_for_concurrency: HashSet::new(),
        }
    }
}

impl fmt::Debug for SaveChangesData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SaveChangesData")
            .field("session_commands", &self.session_commands.len())
            .field("deferred_commands", &self.deferred_commands.len())
            .finish_non_exhaustive()
    }
}

/// Serializes a tracked entity into the document `save_changes` would write (C#'s
/// `JsonConverter.ToBlittable(entity, documentInfo)`), raising the conversion events.
pub(crate) fn entity_to_document(
    info: &DocumentInfo,
    conventions: &DocumentConventions,
    events: &SessionEvents,
) -> Result<Value> {
    let id = info.id.as_str();
    if !events.before_conversion_to_document.is_empty() {
        let handlers = events.before_conversion_to_document.snapshot();
        info.entity.visit(id, &mut |entity| {
            let event = BeforeConversionToDocumentEvent { id, entity };
            for handler in &handlers {
                handler(&event);
            }
        });
    }
    let value = info.entity.to_value(id)?;
    let descriptor = info.entity.descriptor();
    let body = to_document_body(
        value,
        identity_property(&descriptor, conventions),
        info.unknown_fields.as_ref(),
        id,
        info.entity.type_name(),
    )?;
    let mut document = with_metadata(body, &info.metadata);
    if !events.after_conversion_to_document.is_empty() {
        let handlers = events.after_conversion_to_document.snapshot();
        let mut ran = false;
        info.entity.visit(id, &mut |entity| {
            ran = true;
            let mut event = AfterConversionToDocumentEvent {
                id,
                entity: Some(entity),
                document: &mut document,
            };
            for handler in &handlers {
                handler(&mut event);
            }
        });
        if !ran {
            let mut event = AfterConversionToDocumentEvent {
                id,
                entity: None,
                document: &mut document,
            };
            for handler in &handlers {
                handler(&mut event);
            }
        }
    }
    Ok(document)
}

/// The property the session strips from stored documents and fills on load (C#'s
/// `GetIdentityProperty`, with `AddIdFieldToDynamicObjects` for dynamic documents).
pub(crate) fn identity_property<'a>(
    descriptor: &'a DocumentDescriptor,
    conventions: &DocumentConventions,
) -> Option<&'a str> {
    if descriptor.dynamic && !conventions.add_id_field_to_dynamic_objects() {
        return None;
    }
    descriptor.identity_property
}

/// Whether ids are written into entities of this type (C#'s `TrySetIdentity`).
fn writes_identity(descriptor: &DocumentDescriptor, conventions: &DocumentConventions) -> bool {
    !descriptor.dynamic || conventions.add_id_field_to_dynamic_objects()
}

impl AdvancedSessionOperations {
    fn dirty_flags(&self) -> bool {
        self.change_tracking == ChangeTracking::DirtyFlags
    }

    pub(crate) fn next_seq(&mut self) -> u64 {
        self.seq += 1;
        self.seq
    }

    /// Whether an id is generated by the server: empty, or ending with `|` or the identity
    /// parts separator (C#'s `AssertNoNonUniqueInstance` test).
    pub(crate) fn is_server_generated(&self, id: &str) -> bool {
        id.is_empty()
            || id.ends_with('|')
            || id.ends_with(self.conventions.identity_parts_separator())
    }

    /// Port of `IncrementRequestCount`.
    pub(crate) fn increment_request_count(&mut self) -> Result<()> {
        self.number_of_requests += 1;
        if self.number_of_requests > self.max_number_of_requests_per_session {
            return Err(Error::invalid_operation(format!(
                "The maximum number of requests ({}) allowed for this session has been reached. \
                 Raven limits the number of remote calls that a session is allowed to make as an early warning system. \
                 Sessions are expected to be short lived, and Raven provides facilities like load_many to load multiple documents at once \
                 and batch saves (call save_changes only once). You can increase the limit with the conventions' \
                 max_number_of_requests_per_session or the session's set_max_number_of_requests_per_session, \
                 but it is advisable that you look into reducing the number of remote calls first, since that will speed up your application \
                 significantly and result in a more responsive application.",
                self.max_number_of_requests_per_session
            )));
        }
        Ok(())
    }

    /// Port of `AssertNoIncludesInNonTrackingSession`.
    pub(crate) fn assert_no_includes_in_non_tracking_session(&self) -> Result<()> {
        if self.no_tracking {
            return Err(Error::invalid_operation(
                "Cannot register includes when no-tracking is enabled. Included documents are not tracked, so subsequent load operations for that data will still trigger additional server requests. To avoid confusion, include operations are disallowed when tracking is disabled on the session or query.",
            ));
        }
        Ok(())
    }

    fn assert_tracking(&self) -> Result<()> {
        if self.no_tracking {
            return Err(Error::invalid_operation(
                "Cannot store entity. Entity tracking is disabled in this session.",
            ));
        }
        Ok(())
    }

    // --- DocumentsById ------------------------------------------------------------------------

    pub(crate) fn tracked_key(&self, id: &str) -> Option<EntityKey> {
        self.documents_by_id.get(&id_key(id)).copied()
    }

    /// The tracking data of the document with this id (for features that change a tracked
    /// document's state: attachments, counters, revisions).
    pub(crate) fn info_by_id(&self, id: &str) -> Option<&DocumentInfo> {
        self.tracked_key(id)
            .and_then(|key| self.documents_by_entity.get(&key))
    }

    /// The tracked document `id` after a command of the batch gave it a new change vector
    /// (an attachment or a counter command): sets it on the document info and, as the
    /// Node.js client does, on the change vector the read check of
    /// [`WritesAndReads`](OptimisticConcurrencyMode::WritesAndReads) sends (C# 7.2 sets only
    /// the document info, so the next save's check would fail on the session's own change).
    /// `None` when the session doesn't track the document.
    pub(crate) fn update_change_vector(
        &mut self,
        id: &str,
        change_vector: Option<&str>,
    ) -> Option<&mut DocumentInfo> {
        let key = self.tracked_key(id)?;
        if let Some(change_vector) = change_vector {
            self.tracked_entities_holder
                .try_update(id, Some(change_vector));
        }
        let info = self.documents_by_entity.get_mut(&key)?;
        if let Some(change_vector) = change_vector {
            info.change_vector = Some(change_vector.to_owned());
        }
        Some(info)
    }

    /// Port of `IsDeleted`: the id is known to be missing or deleted in this session.
    pub(crate) fn is_deleted(&self, id: &str) -> bool {
        self.known_missing_ids.contains(&id_key(id))
    }

    /// Port of `IsLoadedOrDeleted`.
    pub(crate) fn is_loaded_or_deleted(&self, id: &str) -> bool {
        let key = id_key(id);
        self.documents_by_id.contains_key(&key)
            || self.known_missing_ids.contains(&key)
            || self.included_documents_by_id.contains_key(&key)
    }

    /// Port of `GetDocumentInfo(entity)`: the tracking data of a handle.
    pub(crate) fn document_info<T>(&self, doc: &Doc<T>) -> Result<&DocumentInfo> {
        match self.documents_by_entity.get(&doc.key()) {
            Some(info) => Ok(info),
            None => Err(untracked(doc.id(), std::any::type_name::<T>())),
        }
    }

    pub(crate) fn document_info_mut<T>(&mut self, doc: &Doc<T>) -> Result<&mut DocumentInfo> {
        match self.documents_by_entity.get_mut(&doc.key()) {
            Some(info) => Ok(info),
            None => Err(untracked(doc.id(), std::any::type_name::<T>())),
        }
    }

    /// The handle of a tracked entity, as a `T`.
    pub(crate) fn handle<T: Document>(&self, key: EntityKey) -> Result<Doc<T>> {
        let Some(info) = self.documents_by_entity.get(&key) else {
            return Err(Error::invalid_operation(
                "The entity is no longer tracked by the session",
            ));
        };
        let any: Arc<dyn Any + Send + Sync> = info.entity.clone();
        match any.downcast::<Cell<T>>() {
            Ok(cell) => Ok(Doc::from_cell(cell)),
            Err(_) => {
                let expected = T::DESCRIPTOR
                    .type_name
                    .unwrap_or(std::any::type_name::<T>());
                let actual = info.entity.type_name();
                Err(Error::TypeMismatch {
                    message: format!(
                        "Document '{}' is tracked by this session as {actual} and can't be loaded as {expected}. Use one type per document in a session (an enum for polymorphic documents), or a separate session.",
                        info.id
                    ),
                    id: info.id.clone(),
                    expected: expected.to_owned(),
                    actual: actual.to_owned(),
                })
            }
        }
    }

    /// Port of `RegisterMissing`.
    pub(crate) fn register_missing(&mut self, id: &str) {
        if self.no_tracking {
            return;
        }
        self.add_known_missing(id);
    }

    /// Port of `KnownMissingIdsHolder.Add` (7.2): a missing id is tracked as "must not
    /// exist" (an empty change vector).
    fn add_known_missing(&mut self, id: &str) {
        self.tracked_entities_holder.try_add(id, Some(""));
        self.known_missing_ids.insert(id_key(id));
    }

    /// Port of `KnownMissingIdsHolder.AddWithTracking`: a deleted document stays tracked
    /// with its change vector.
    fn add_known_missing_with_tracking(&mut self, id: &str, change_vector: Option<&str>) {
        self.tracked_entities_holder.try_update(id, change_vector);
        self.known_missing_ids.insert(id_key(id));
    }

    /// Port of `KnownMissingIdsHolder.AddWithoutTracking`.
    fn add_known_missing_without_tracking(&mut self, id: &str) {
        self.tracked_entities_holder.try_remove(id);
        self.known_missing_ids.insert(id_key(id));
    }

    /// Port of `RegisterIncludes`: keeps included documents (raw) until they are loaded.
    pub(crate) fn register_includes(&mut self, includes: &Map<String, Value>) {
        if self.no_tracking {
            return;
        }
        for document in includes.values() {
            if document.is_null() || is_conflict(document) {
                continue;
            }
            let Ok((id, change_vector)) = id_and_change_vector(document) else {
                continue;
            };
            let key = id_key(&id);
            if self.documents_by_id.contains_key(&key) {
                continue;
            }
            self.included_documents_by_id.insert(key, document.clone());
            self.tracked_entities_holder
                .try_add(&id, Some(&change_vector));
        }
    }

    /// Port of `RegisterMissingIncludes`.
    pub(crate) fn register_missing_includes(
        &mut self,
        results: &[Value],
        includes: &Map<String, Value>,
        include_paths: &[String],
    ) {
        if self.no_tracking || include_paths.is_empty() {
            return;
        }
        let separator = self.conventions.identity_parts_separator();
        let mut missing = Vec::new();
        for result in results {
            if result.is_null() {
                continue;
            }
            for include in include_paths {
                if include == "id()" {
                    continue;
                }
                includes_util::include(result, include, separator, &mut |id| {
                    if self.is_loaded_or_deleted(id) {
                        return;
                    }
                    if let Some(document) = includes.get(id)
                        && is_conflict(document)
                    {
                        return;
                    }
                    missing.push(id.to_owned());
                });
            }
        }
        for id in missing {
            self.register_missing(&id);
        }
    }

    /// Port of `CheckIfIdAlreadyIncluded`: whether every id (and what the include paths
    /// point to) is already in the session, so a load needs no request.
    pub(crate) fn check_if_id_already_included(&self, ids: &[String], includes: &[String]) -> bool {
        let separator = self.conventions.identity_parts_separator();
        for id in ids {
            let key = id_key(id);
            if self.known_missing_ids.contains(&key) {
                continue;
            }
            let document = match self.documents_by_id.get(&key) {
                Some(entity_key) => match self.documents_by_entity.get(entity_key) {
                    Some(info) => info.document.as_ref(),
                    None => return false,
                },
                None => match self.included_documents_by_id.get(&key) {
                    Some(document) => Some(document),
                    None => return false,
                },
            };
            if includes.is_empty() {
                continue;
            }
            let Some(document) = document else {
                // A new entity: its includes can't be in the session from a load.
                continue;
            };
            for include in includes {
                let mut has_all = true;
                includes_util::include(document, include, separator, &mut |included| {
                    has_all &= self.is_loaded_or_deleted(included);
                });
                if !has_all {
                    return false;
                }
            }
        }
        true
    }

    // --- tracking ---------------------------------------------------------------------------

    /// Deserializes a document into `T`, raising the conversion events (C#'s
    /// `JsonConverter.FromBlittable`). Returns the entity and the document as the events left
    /// it.
    fn convert_to_entity<T: Document>(&self, id: &str, mut document: Value) -> Result<(T, Value)> {
        if !self.events.before_conversion_to_entity.is_empty() {
            let entity_type = entity_type_of::<T>();
            for handler in self.events.before_conversion_to_entity.snapshot() {
                handler(&mut BeforeConversionToEntityEvent {
                    id,
                    entity_type,
                    document: &mut document,
                });
            }
        }
        let mut entity: T = deserialize_entity(&document, id)?;
        if writes_identity(&T::DESCRIPTOR, &self.conventions) {
            entity.set_identity(id);
        }
        if !self.events.after_conversion_to_entity.is_empty() {
            for handler in self.events.after_conversion_to_entity.snapshot() {
                handler(&mut AfterConversionToEntityEvent {
                    id,
                    document: &document,
                    entity: &mut entity,
                });
            }
        }
        Ok((entity, document))
    }

    /// The fields of `document` that `T` doesn't have, when the conventions and the type ask
    /// for them to be preserved.
    pub(crate) fn unknown_fields_of<T: Document>(
        &self,
        document: &Value,
        entity: &T,
    ) -> Result<Option<UnknownFields>> {
        if !self
            .conventions
            .preserve_document_properties_not_found_on_model()
            || !T::DESCRIPTOR.preserve_unknown_fields
        {
            return Ok(None);
        }
        let reserialized = serde_json::to_value(entity)
            .map_err(|e| Error::serialization(std::any::type_name::<T>(), e))?;
        Ok(UnknownFields::find(document, &reserialized))
    }

    /// Port of `TrackEntity<T>(DocumentInfo)`: the entity for a document from the server. An
    /// entity the session already tracks wins over the server's copy ("we adhere to the
    /// current Unit of Work instance").
    pub(crate) fn track_entity<T: Document>(
        &mut self,
        document: Value,
        no_tracking: bool,
    ) -> Result<Doc<T>> {
        let (id, change_vector) = id_and_change_vector(&document)?;
        let no_tracking = self.no_tracking || no_tracking;
        let key = id_key(&id);
        if let Some(&entity_key) = self.documents_by_id.get(&key) {
            if !no_tracking {
                self.included_documents_by_id.remove(&key);
                let change_vector = self
                    .documents_by_entity
                    .get(&entity_key)
                    .and_then(|info| info.change_vector.clone());
                self.tracked_entities_holder
                    .set(&id, change_vector.as_deref());
            }
            return self.handle(entity_key);
        }
        if no_tracking {
            let (entity, _) = self.convert_to_entity::<T>(&id, document)?;
            return Ok(Doc::new(entity, Some(id)));
        }
        self.included_documents_by_id.remove(&key);
        let (entity, document) = self.convert_to_entity::<T>(&id, document)?;
        let unknown_fields = self.unknown_fields_of(&document, &entity)?;
        let doc = Doc::new(entity, Some(id.clone()));
        let seq = self.next_seq();
        self.tracked_entities_holder.set(&id, Some(&change_vector));
        let info = DocumentInfo {
            id,
            change_vector: Some(change_vector),
            concurrency_check_mode: ConcurrencyCheckMode::Auto,
            ignore_changes: false,
            metadata: metadata_of(&document),
            metadata_changed: false,
            document: Some(document),
            unknown_fields,
            entity: doc.cell().clone(),
            deleted: false,
            pending_dirty: false,
            seq,
        };
        self.documents_by_entity.insert(doc.key(), info);
        self.documents_by_id.insert(key, doc.key());
        Ok(doc)
    }

    /// Port of `GetRevisionOperation.GetRevision<T>(document)`: the entity of a revision. It
    /// is tracked with `IgnoreChanges` (so `save_changes` never writes it) and not by id, so
    /// it doesn't replace the document's own entity. A no-tracking session doesn't track it.
    pub(crate) fn track_revision<T: Document>(&mut self, document: Value) -> Result<Doc<T>> {
        let (id, change_vector) = id_and_change_vector(&document)?;
        let (entity, document) = self.convert_to_entity::<T>(&id, document)?;
        if self.no_tracking {
            return Ok(Doc::new(entity, Some(id)));
        }
        let unknown_fields = self.unknown_fields_of(&document, &entity)?;
        let doc = Doc::new(entity, Some(id.clone()));
        let seq = self.next_seq();
        let info = DocumentInfo {
            id,
            change_vector: Some(change_vector),
            concurrency_check_mode: ConcurrencyCheckMode::Auto,
            ignore_changes: true,
            metadata: metadata_of(&document),
            metadata_changed: false,
            document: Some(document),
            unknown_fields,
            entity: doc.cell().clone(),
            deleted: false,
            pending_dirty: false,
            seq,
        };
        self.documents_by_entity.insert(doc.key(), info);
        Ok(doc)
    }

    /// Port of `LoadOperation.GetDocument<T>(id)`: the tracked entity for an id the session
    /// knows (tracked or included), or `None`.
    pub(crate) fn get_tracked_document<T: Document>(&mut self, id: &str) -> Result<Option<Doc<T>>> {
        if self.is_deleted(id) {
            return Ok(None);
        }
        let key = id_key(id);
        if let Some(&entity_key) = self.documents_by_id.get(&key) {
            return self.handle(entity_key).map(Some);
        }
        if let Some(document) = self.included_documents_by_id.get(&key) {
            let document = document.clone();
            return self.track_entity(document, false).map(Some);
        }
        Ok(None)
    }

    /// Port of `DocumentsById.Add` for documents a load returned: tracked ones keep the
    /// session's copy; others wait in the included documents until loaded with a type.
    pub(crate) fn add_loaded_document(&mut self, document: &Value) -> Result<String> {
        let (id, _) = id_and_change_vector(document)?;
        let key = id_key(&id);
        if !self.documents_by_id.contains_key(&key) {
            self.included_documents_by_id.insert(key, document.clone());
        }
        Ok(id)
    }

    // --- storing ------------------------------------------------------------------------------

    /// Port of `StoreInternal` for a new entity (an owned value can't already be tracked).
    pub(crate) fn store_internal<T: Document>(
        &mut self,
        mut entity: T,
        id: String,
        change_vector: Option<String>,
        mode: ConcurrencyCheckMode,
    ) -> Result<Doc<T>> {
        self.assert_tracking()?;
        let entity_type = entity_type_of::<T>();
        // Store it back into the Id field so the client has access to it.
        if writes_identity(&T::DESCRIPTOR, &self.conventions) {
            entity.set_identity(&id);
        }
        let any_key: DeferredKey = (id.clone(), CommandType::ClientAnyCommand, None);
        if self.deferred_commands_dictionary.contains_key(&any_key) {
            return Err(Error::invalid_operation(format!(
                "Can't store document, there is a deferred command registered for this document in the session. Document id: {id}"
            )));
        }
        let server_generated = self.is_server_generated(&id);
        // Port of AssertNoNonUniqueInstance: made even for generated ids, because users can
        // replace id generation and generate duplicates.
        if !server_generated && self.documents_by_id.contains_key(&id_key(&id)) {
            return Err(Error::NonUniqueObject {
                message: format!("Attempted to associate a different object with id '{id}'."),
            });
        }
        let mut meta = Map::new();
        if let Some(collection) = self
            .conventions
            .collection_name_for_entity(EntityRef::with_type(&entity, entity_type))?
        {
            meta.insert(metadata::COLLECTION.to_owned(), Value::String(collection));
        }
        if let Some((key, name)) = self.conventions.type_name_metadata(&entity_type) {
            meta.insert(key.to_owned(), Value::String(name));
        }
        if !server_generated {
            self.known_missing_ids.remove(&id_key(&id));
        }
        // Port of the cluster-wide branch of StoreEntityInUnitOfWork: a new document whose
        // atomic guard is known to be missing is stored with that guard's change vector.
        let change_vector = match change_vector {
            None if self.transaction_mode == TransactionMode::ClusterWide => {
                self.missing_atomic_guard_change_vector(&id)
            }
            change_vector => change_vector,
        };
        let doc = Doc::new(entity, (!server_generated).then(|| id.clone()));
        let seq = self.next_seq();
        let info = DocumentInfo {
            id: id.clone(),
            change_vector,
            concurrency_check_mode: mode,
            ignore_changes: false,
            metadata: meta,
            metadata_changed: false,
            document: None,
            unknown_fields: None,
            entity: doc.cell().clone(),
            deleted: false,
            pending_dirty: false,
            seq,
        };
        let change_vector = info.change_vector.clone();
        self.documents_by_entity.insert(doc.key(), info);
        if !server_generated {
            self.documents_by_id.insert(id_key(&id), doc.key());
            // C# tracks the id the server will complete too; there is nothing to check for
            // it, so it isn't tracked here.
            self.tracked_entities_holder
                .try_add(&id, change_vector.as_deref());
        }
        Ok(doc)
    }

    // --- deleting -----------------------------------------------------------------------------

    /// Port of `Delete<T>(T entity)`.
    pub(crate) fn delete_entity<T>(&mut self, doc: &Doc<T>) -> Result<()> {
        let Some(info) = self.documents_by_entity.get_mut(&doc.key()) else {
            return Err(Error::invalid_operation(format!(
                "{} is not associated with the session, cannot delete unknown entity instance",
                doc.id()
                    .unwrap_or_else(|| std::any::type_name::<T>().to_owned())
            )));
        };
        info.deleted = true;
        let id = info.id.clone();
        let change_vector = info.change_vector.clone();
        let key = id_key(&id);
        self.included_documents_by_id.remove(&key);
        self.counters_by_doc_id.remove(&key);
        self.add_known_missing_with_tracking(&id, change_vector.as_deref());
        Ok(())
    }

    /// Port of `Delete(string id, string expectedChangeVector)`.
    pub(crate) fn delete_by_id_internal(
        &mut self,
        id: &str,
        expected_change_vector: Option<&str>,
    ) -> Result<()> {
        if id.is_empty() {
            return Err(Error::invalid_argument("id cannot be empty"));
        }
        let mut change_vector = None;
        let mut original_change_vector = None;
        if let Some(entity_key) = self.tracked_key(id) {
            if let Some(info) = self.documents_by_entity.get(&entity_key) {
                let document = entity_to_document(info, &self.conventions, &self.events)?;
                if entity_changed(&document, info.document.as_ref(), &info.id, None) {
                    return Err(Error::invalid_operation(
                        "Can't delete changed entity using identifier. Use delete(&doc) instead.",
                    ));
                }
                change_vector = info.change_vector.clone();
                original_change_vector = info.change_vector.clone();
            }
            self.documents_by_entity.remove(&entity_key);
            self.documents_by_id.remove(&id_key(id));
            self.add_known_missing_with_tracking(id, change_vector.as_deref());
        } else {
            self.add_known_missing_without_tracking(id);
        }
        self.counters_by_doc_id.remove(&id_key(id));
        let change_vector = if self.optimistic_concurrency_mode != OptimisticConcurrencyMode::None {
            change_vector
        } else {
            None
        };
        let command =
            DeleteCommandData::new(id, expected_change_vector.or(change_vector.as_deref()))
                .original_change_vector(
                    expected_change_vector.or(original_change_vector.as_deref()),
                );
        self.defer_command(DeferredCommand::Delete(command));
        Ok(())
    }

    // --- deferred commands --------------------------------------------------------------------

    /// Port of `Defer` and `DeferInternal`.
    pub(crate) fn defer_command(&mut self, command: DeferredCommand) {
        let index = self.deferred_commands.len();
        let data = command.command();
        let command_type = data.command_type();
        let name = data.name().map(str::to_owned);
        let ids: Vec<(String, CommandType, Option<String>)> = match (&command, data.id()) {
            (DeferredCommand::BatchPatch(patch), _) => patch
                .ids()
                .map(|(id, _)| (id.to_owned(), CommandType::Patch, name.clone()))
                .collect(),
            (_, Some(id)) => vec![(id.to_owned(), command_type, name)],
            (_, None) => Vec::new(),
        };
        for (id, command_type, name) in ids {
            let modifies_document = !matches!(
                command_type,
                CommandType::AttachmentPut
                    | CommandType::AttachmentDelete
                    | CommandType::AttachmentCopy
                    | CommandType::AttachmentMove
                    | CommandType::Counters
                    | CommandType::TimeSeries
                    | CommandType::TimeSeriesWithIncrements
                    | CommandType::TimeSeriesCopy
            );
            self.deferred_commands_dictionary
                .insert((id.clone(), command_type, name), index);
            self.deferred_commands_dictionary
                .insert((id.clone(), CommandType::ClientAnyCommand, None), index);
            if modifies_document {
                self.deferred_commands_dictionary
                    .insert((id, CommandType::ClientModifyDocumentCommand, None), index);
            }
        }
        self.deferred_commands.push(command);
    }

    fn deferred_conflict(&self, id: &str, command_type: CommandType) -> Option<&dyn CommandData> {
        self.deferred_commands_dictionary
            .get(&(id.to_owned(), command_type, None))
            .and_then(|&index| self.deferred_commands.get(index))
            .map(DeferredCommand::command)
    }

    // --- change detection ---------------------------------------------------------------------

    /// Port of `EntityChanged` for one tracked entity. A borrowed entity counts as changed:
    /// the session can't look without blocking.
    fn info_changed(&self, info: &DocumentInfo) -> bool {
        if !info.may_have_changed(self.dirty_flags()) {
            return false;
        }
        match entity_to_document(info, &self.conventions, &self.events) {
            Ok(document) => entity_changed(&document, info.document.as_ref(), &info.id, None),
            Err(_) => true,
        }
    }

    /// Port of `HasChanged(entity)`.
    pub(crate) fn has_changed_internal<T>(&self, doc: &Doc<T>) -> bool {
        self.documents_by_entity
            .get(&doc.key())
            .is_some_and(|info| self.info_changed(info))
    }

    /// Port of `HasChanges`.
    pub(crate) fn has_changes_internal(&self) -> bool {
        self.documents_by_entity
            .values()
            .any(|info| self.info_changed(info))
            || self.documents_by_entity.values().any(|info| info.deleted)
            || !self.deferred_commands.is_empty()
    }

    fn changes_of(&self, info: &DocumentInfo, changes: &mut ChangesById) -> Result<()> {
        if !info.may_have_changed(self.dirty_flags()) {
            return Ok(());
        }
        let document = entity_to_document(info, &self.conventions, &self.events)?;
        entity_changed(&document, info.document.as_ref(), &info.id, Some(changes));
        Ok(())
    }

    /// Port of `WhatChanged`.
    pub(crate) fn what_changed_internal(&self) -> Result<HashMap<String, Vec<DocumentsChanges>>> {
        let mut changes = ChangesById::new();
        for &entity_key in self.documents_by_id.values() {
            if let Some(info) = self.documents_by_entity.get(&entity_key) {
                self.changes_of(info, &mut changes)?;
            }
        }
        for info in self
            .documents_by_entity
            .values()
            .filter(|info| info.deleted)
        {
            changes.insert(
                info.id.clone(),
                vec![DocumentsChanges::document(ChangeType::DocumentDeleted)],
            );
        }
        Ok(changes)
    }

    /// Port of `WhatChangedFor(entity)`.
    pub(crate) fn what_changed_for_internal<T>(
        &self,
        doc: &Doc<T>,
    ) -> Result<Vec<DocumentsChanges>> {
        let Some(info) = self.documents_by_entity.get(&doc.key()) else {
            return Ok(Vec::new());
        };
        if info.deleted {
            return Ok(vec![DocumentsChanges::document(
                ChangeType::DocumentDeleted,
            )]);
        }
        let mut changes = ChangesById::new();
        self.changes_of(info, &mut changes)?;
        Ok(changes.remove(&info.id).unwrap_or_default())
    }

    // --- evict and clear ----------------------------------------------------------------------

    /// Port of `Evict<T>(T entity)`.
    pub(crate) fn evict_internal<T>(&mut self, doc: &Doc<T>) {
        if let Some(info) = self.documents_by_entity.remove(&doc.key()) {
            let key = id_key(&info.id);
            if self.documents_by_id.get(&key) == Some(&doc.key()) {
                self.documents_by_id.remove(&key);
            }
            self.counters_by_doc_id.remove(&key);
            self.time_series_by_doc_id.remove(&key);
            self.tracked_entities_holder.try_remove(&info.id);
        }
    }

    /// Port of `Clear`.
    pub(crate) fn clear_internal(&mut self) {
        self.documents_by_entity.clear();
        self.documents_by_id.clear();
        self.included_documents_by_id.clear();
        self.known_missing_ids.clear();
        self.counters_by_doc_id.clear();
        self.deferred_commands.clear();
        self.deferred_commands_dictionary.clear();
        self.clear_cluster_session();
        self.pending_lazy_operations.clear();
        self.tracked_entities_holder.clear();
    }

    // --- save_changes -------------------------------------------------------------------------

    fn sorted_keys(&self) -> Vec<EntityKey> {
        let mut keys: Vec<(u64, EntityKey)> = self
            .documents_by_entity
            .iter()
            .map(|(key, info)| (info.seq, *key))
            .collect();
        keys.sort_unstable();
        keys.into_iter().map(|(_, key)| key).collect()
    }

    /// Port of `PrepareForSaveChanges`: deletes, then puts, then forced revisions, then the
    /// deferred commands. On failure nothing in the session changes.
    pub(crate) fn prepare_for_save_changes(&mut self) -> Result<SaveChangesData> {
        let mut result = SaveChangesData::new();
        let keys = self.sorted_keys();
        if let Err(error) = self
            .prepare_for_entities_deletion(&keys, &mut result)
            .and_then(|()| self.prepare_for_entities_puts(&keys, &mut result))
        {
            self.restore_after_failed_save(&result);
            return Err(error);
        }
        self.prepare_for_creating_revisions_from_ids(&mut result);
        if let Err(error) = self.prepare_compare_exchange_entities(&mut result) {
            self.restore_after_failed_save(&result);
            return Err(error);
        }
        if let Err(error) = self.invoke_on_before_save_changes() {
            self.restore_after_failed_save(&result);
            return Err(error);
        }
        result.deferred_commands = self
            .deferred_commands
            .iter()
            .map(DeferredCommand::for_batch)
            .collect();
        // Port of TrackedEntitiesHolder.PrepareForEntitiesTrack: the check goes first.
        if let Some(command) = self
            .tracked_entities_holder
            .command(&result.ids_already_checked_for_concurrency)
        {
            result.session_commands.insert(0, Box::new(command));
            result.slots.insert(0, CommandSlot::Other);
        }
        Ok(result)
    }

    /// Port of the end of `PrepareForSaveChanges`: every deferred command's
    /// `OnBeforeSaveChanges`, in the order they were deferred.
    fn invoke_on_before_save_changes(&mut self) -> Result<()> {
        for index in 0..self.deferred_commands.len() {
            // The command leaves the list while it runs, so it can look at the session;
            // the list keeps its length for `deferred_commands_count` and `has_changes`.
            let mut command = std::mem::replace(
                &mut self.deferred_commands[index],
                DeferredCommand::Other(Arc::new(EmptyCommand)),
            );
            let result = command.on_before_save_changes(self);
            self.deferred_commands[index] = command;
            result?;
        }
        Ok(())
    }

    /// Port of `PrepareForEntitiesDeletion` (without the `changes` part, which is in
    /// `what_changed`).
    fn prepare_for_entities_deletion(
        &self,
        keys: &[EntityKey],
        result: &mut SaveChangesData,
    ) -> Result<()> {
        for key in keys {
            let Some(info) = self.documents_by_entity.get(key) else {
                continue;
            };
            if !info.deleted {
                continue;
            }
            if let Some(command) = self.deferred_conflict(&info.id, CommandType::ClientAnyCommand) {
                // Explicitly fail for every type of deferred command: a deleted document
                // takes part in nothing else.
                return Err(Error::invalid_operation(format!(
                    "Cannot perform save because document {} has been deleted by the session and is also taking part in deferred {} command",
                    info.id,
                    command.command_type().as_str()
                )));
            }
            result.documents_by_entity_to_remove.push(*key);
            result.documents_by_id_to_remove.push(info.id.clone());
            let change_vector =
                if self.optimistic_concurrency_mode != OptimisticConcurrencyMode::None {
                    info.change_vector.as_deref()
                } else {
                    None
                };
            let handlers = self.events.before_delete.snapshot();
            if !handlers.is_empty() {
                let mut ran = false;
                info.entity.visit(&info.id, &mut |entity| {
                    ran = true;
                    let event = BeforeDeleteEvent {
                        document_id: &info.id,
                        entity: Some(entity),
                        metadata: Some(&info.metadata),
                    };
                    for handler in &handlers {
                        handler(&event);
                    }
                });
                if !ran {
                    let event = BeforeDeleteEvent {
                        document_id: &info.id,
                        entity: None,
                        metadata: Some(&info.metadata),
                    };
                    for handler in &handlers {
                        handler(&event);
                    }
                }
            }
            if change_vector.is_some() {
                result
                    .ids_already_checked_for_concurrency
                    .insert(id_key(&info.id));
            }
            let command = DeleteCommandData::new(info.id.clone(), change_vector)
                .original_change_vector(info.change_vector.as_deref());
            result.session_commands.push(Box::new(command));
            result.slots.push(CommandSlot::Delete);
        }
        Ok(())
    }

    /// Port of `PrepareForEntitiesPuts`.
    /// The cluster-transaction part of C#'s `ActionsToRunOnSuccess.UpdateEntityDocumentInfo`:
    /// a changed document last written by a cluster-wide transaction raises the session's
    /// `last_cluster_transaction_index` to that transaction's index (the change vector's entry
    /// for the cluster transaction id), so the batch waits for the server to have applied it.
    ///
    /// On RavenDB 7.2 a change vector can be two joined with `|`; the last one is read, and
    /// more than two fail with [`Error::InvalidOperation`], as in C#.
    fn update_entity_document_info(&self, id: &str, change_vector: Option<&str>) -> Result<()> {
        let Some(cluster_id) = self.session_info.cluster_transaction_id() else {
            return Ok(());
        };
        let Some(change_vector) = change_vector else {
            return Ok(());
        };
        let index = cluster_transaction_index(id, change_vector, &cluster_id)?;
        if index > 0 {
            let last = self.session_info.last_cluster_transaction_index();
            self.session_info
                .set_last_cluster_transaction_index(Some(last.unwrap_or(0).max(index)));
        }
        Ok(())
    }

    fn prepare_for_entities_puts(
        &mut self,
        keys: &[EntityKey],
        result: &mut SaveChangesData,
    ) -> Result<()> {
        let dirty_flags = self.dirty_flags();
        let before_store = self.events.before_store.snapshot();
        let check_ignore = self.conventions.has_should_ignore_entity_changes();
        for key in keys {
            let Some(info) = self.documents_by_entity.get(key) else {
                continue;
            };
            if info.ignore_changes {
                continue;
            }
            if check_ignore {
                let mut ignore = false;
                let entity_type = info.entity.entity_type();
                let conventions = &self.conventions;
                info.entity.visit(&info.id, &mut |entity| {
                    ignore = conventions.should_ignore_entity_changes(
                        EntityRef::from_any(entity, entity_type),
                        &info.id,
                    );
                });
                if ignore {
                    continue;
                }
            }
            if info.deleted || (!info.id.is_empty() && self.is_deleted(&info.id)) {
                continue;
            }
            if !info.may_have_changed(dirty_flags) {
                continue;
            }
            if info.entity.take_dirty() {
                result.taken.push(*key);
            }
            let mut document = entity_to_document(info, &self.conventions, &self.events)?;
            if !entity_changed(&document, info.document.as_ref(), &info.id, None) {
                continue;
            }
            if let Some(command) =
                self.deferred_conflict(&info.id, CommandType::ClientModifyDocumentCommand)
            {
                return Err(Error::invalid_operation(format!(
                    "Cannot perform save because document {} has been modified by the session and is also taking part in deferred {} command",
                    info.id,
                    command.command_type().as_str()
                )));
            }
            if !before_store.is_empty() {
                let conventions = self.conventions.clone();
                let Some(info) = self.documents_by_entity.get_mut(key) else {
                    continue;
                };
                let entity_type = info.entity.entity_type();
                let id = info.id.clone();
                let metadata = &mut info.metadata;
                let mut metadata_accessed = false;
                info.entity.visit_mut(&id, &mut |entity| {
                    let mut event = BeforeStoreEvent::new(&id, entity, entity_type, metadata);
                    for handler in &before_store {
                        handler(&mut event);
                    }
                    metadata_accessed |= event.metadata_accessed();
                })?;
                if metadata_accessed {
                    info.metadata_changed = true;
                }
                document = entity_to_document(info, &conventions, &self.events)?;
            }
            let Some(info) = self.documents_by_entity.get(key) else {
                continue;
            };
            if !self.is_server_generated(&info.id) {
                result.documents_by_id_to_remove.push(info.id.clone());
            }
            self.update_entity_document_info(&info.id, info.change_vector.as_deref())?;
            result
                .document_infos_to_update
                .push((*key, document.clone()));
            let change_vector =
                if self.optimistic_concurrency_mode != OptimisticConcurrencyMode::None {
                    // If the user didn't provide a change vector, test for an empty one.
                    (info.concurrency_check_mode != ConcurrencyCheckMode::Disabled)
                        .then(|| info.change_vector.clone().unwrap_or_default())
                } else if info.concurrency_check_mode == ConcurrencyCheckMode::Forced {
                    info.change_vector.clone()
                } else {
                    None
                };
            let force_revision = self
                .ids_for_creating_forced_revisions
                .remove(&id_key(&info.id))
                .map(|(_, strategy)| strategy)
                .unwrap_or(ForceRevisionStrategy::None);
            if change_vector.is_some() {
                result
                    .ids_already_checked_for_concurrency
                    .insert(id_key(&info.id));
            }
            let command =
                PutCommandData::new(info.id.clone(), change_vector.as_deref(), &document)?
                    .original_change_vector(info.change_vector.as_deref())
                    .force_revision_creation_strategy(force_revision);
            result.session_commands.push(Box::new(command));
            result.slots.push(CommandSlot::Put(*key));
        }
        Ok(())
    }

    /// Port of `PrepareForCreatingRevisionsFromIds`.
    fn prepare_for_creating_revisions_from_ids(&mut self, result: &mut SaveChangesData) {
        for (_, (id, _)) in self.ids_for_creating_forced_revisions.drain() {
            result
                .session_commands
                .push(Box::new(ForceRevisionCommandData::new(id)));
            result.slots.push(CommandSlot::Other);
        }
    }

    /// Marks the entities a failed (or abandoned) save took the dirty flag from as changed
    /// again.
    pub(crate) fn restore_after_failed_save(&mut self, result: &SaveChangesData) {
        for key in &result.taken {
            if let Some(info) = self.documents_by_entity.get(key) {
                info.entity.mark_dirty();
            }
        }
    }

    /// Records the entities whose dirty flag this save took, so an abandoned save (a dropped
    /// future) doesn't lose their changes.
    pub(crate) fn mark_pending(&mut self, result: &SaveChangesData) {
        for key in &result.taken {
            if let Some(info) = self.documents_by_entity.get_mut(key) {
                info.pending_dirty = true;
            }
        }
    }

    /// Port of `ActionsToRunOnSuccess.ClearSessionStateAfterSuccessfulSaveChanges`.
    pub(crate) fn clear_session_state_after_successful_save_changes(
        &mut self,
        result: &mut SaveChangesData,
    ) {
        for id in &result.documents_by_id_to_remove {
            self.documents_by_id.remove(&id_key(id));
        }
        for key in &result.documents_by_entity_to_remove {
            self.documents_by_entity.remove(key);
        }
        for (key, document) in result.document_infos_to_update.drain(..) {
            if let Some(info) = self.documents_by_entity.get_mut(&key) {
                info.document = Some(document);
                info.metadata_changed = false;
            }
        }
        for key in &result.taken {
            if let Some(info) = self.documents_by_entity.get_mut(key) {
                info.pending_dirty = false;
            }
        }
        for info in self.documents_by_entity.values_mut() {
            info.deleted = false;
        }
        self.deferred_commands.clear();
        self.deferred_commands_dictionary.clear();
        self.tracked_entities_holder.clear_forced_registrations();
    }

    /// Raises `after_save_changes` for a tracked entity.
    pub(crate) fn invoke_after_save_changes(&self, key: EntityKey) {
        if self.events.after_save_changes.is_empty() {
            return;
        }
        let Some(info) = self.documents_by_entity.get(&key) else {
            return;
        };
        let handlers = self.events.after_save_changes.snapshot();
        let mut ran = false;
        info.entity.visit(&info.id, &mut |entity| {
            ran = true;
            let event = AfterSaveChangesEvent {
                document_id: &info.id,
                entity: Some(entity),
                metadata: &info.metadata,
            };
            for handler in &handlers {
                handler(&event);
            }
        });
        if !ran {
            let event = AfterSaveChangesEvent {
                document_id: &info.id,
                entity: None,
                metadata: &info.metadata,
            };
            for handler in &handlers {
                handler(&event);
            }
        }
    }

    /// Port of `BatchOperation.HandleMetadataModifications`: merges a batch result into the
    /// metadata, sets the id and change vector, and updates the snapshot's metadata.
    pub(crate) fn handle_metadata_modifications(
        &mut self,
        key: EntityKey,
        batch_result: &Map<String, Value>,
        id: &str,
        change_vector: &str,
    ) {
        let conventions = self.conventions.clone();
        let Some(info) = self.documents_by_entity.get_mut(&key) else {
            return;
        };
        for (name, value) in batch_result {
            if name == "Type" {
                continue;
            }
            info.metadata.insert(name.clone(), value.clone());
        }
        info.id = id.to_owned();
        info.change_vector = Some(change_vector.to_owned());
        info.metadata.insert(
            metadata::CHANGE_VECTOR.to_owned(),
            Value::String(change_vector.to_owned()),
        );
        if let Some(Value::Object(document)) = &mut info.document {
            document.insert(
                metadata::KEY.to_owned(),
                Value::Object(info.metadata.clone()),
            );
        }
        let write_identity = writes_identity(&info.entity.descriptor(), &conventions);
        info.entity.assign_id(id, write_identity);
        self.documents_by_id.entry(id_key(id)).or_insert(key);
        self.tracked_entities_holder
            .try_update(id, Some(change_vector));
    }

    /// Port of `BatchOperation.HandleDelete`.
    pub(crate) fn handle_delete_result(&mut self, id: &str) {
        let key = id_key(id);
        if let Some(entity_key) = self.documents_by_id.remove(&key) {
            self.documents_by_entity.remove(&entity_key);
        }
        self.tracked_entities_holder.try_remove(id);
    }

    /// Port of `BatchOperation.HandlePatch` and `HandleJsonPatch` for a tracked document:
    /// the entity is repopulated from the patched document, so every holder of the handle
    /// sees the patch.
    pub(crate) fn handle_patch_result(
        &mut self,
        id: &str,
        mut document: Value,
        change_vector: &str,
        last_modified: Option<&Value>,
    ) {
        let Some(entity_key) = self.tracked_key(id) else {
            return;
        };
        let conventions = self.conventions.clone();
        let Some(info) = self.documents_by_entity.get_mut(&entity_key) else {
            return;
        };
        info.change_vector = Some(change_vector.to_owned());
        let mut meta = metadata_of(&document);
        meta.insert(metadata::ID.to_owned(), Value::String(id.to_owned()));
        meta.insert(
            metadata::CHANGE_VECTOR.to_owned(),
            Value::String(change_vector.to_owned()),
        );
        if let Some(last_modified) = last_modified {
            meta.insert(metadata::LAST_MODIFIED.to_owned(), last_modified.clone());
        }
        if let Value::Object(object) = &mut document {
            object.insert(metadata::KEY.to_owned(), Value::Object(meta.clone()));
        }
        let write_identity = writes_identity(&info.entity.descriptor(), &conventions);
        if let Err(error) = info.entity.populate(&info.id, &document, write_identity) {
            tracing::warn!(id, %error, "the patched document could not be copied into the tracked entity");
        }
        info.metadata = meta;
        info.metadata_changed = false;
        info.document = Some(document);
        // As the Node.js client does (C# 7.2 leaves the tracked change vector of a patched
        // document as it was, so the next save's read check would fail).
        self.tracked_entities_holder
            .try_update(id, Some(change_vector));
        self.invoke_after_save_changes(entity_key);
    }

    /// Updates a tracked entity in place from a fresh copy of its document (C#'s
    /// `RefreshInternal`).
    pub(crate) fn refresh_from<T: Document>(
        &mut self,
        doc: &Doc<T>,
        document: Value,
    ) -> Result<()> {
        let id = self.document_info(doc)?.id.clone();
        let (fresh, document) = self.convert_to_entity::<T>(&id, document)?;
        let unknown_fields = self.unknown_fields_of(&document, &fresh)?;
        doc.try_replace(fresh, &id)?;
        let info = self.document_info_mut(doc)?;
        info.metadata = metadata_of(&document);
        info.metadata_changed = false;
        info.change_vector = info
            .metadata
            .get(metadata::CHANGE_VECTOR)
            .and_then(Value::as_str)
            .map(str::to_owned);
        info.unknown_fields = unknown_fields;
        info.document = Some(document);
        info.pending_dirty = false;
        let change_vector = info.change_vector.clone();
        self.tracked_entities_holder
            .try_update(&id, change_vector.as_deref());
        Ok(())
    }

    /// The number of tracked entities.
    pub(crate) fn tracked_count(&self) -> usize {
        self.documents_by_entity.len()
    }
}

/// The error for a handle the session doesn't track (C#'s `GetDocumentInfo`).
fn untracked(id: Option<String>, type_name: &str) -> Error {
    match id {
        Some(id) => Error::invalid_argument(format!("Document {id} doesn't exist in the session")),
        None => Error::invalid_operation(format!(
            "Could not find the document id for the {type_name}: the session doesn't track it"
        )),
    }
}
