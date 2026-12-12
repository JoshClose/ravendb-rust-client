//! Port of `Raven.Client/Documents/Session/Operations/BatchOperation.cs`: turns the session's
//! changes into one `SingleNodeBatchCommand` and applies its result.
//!
//! Attachment results update the tracked document's `@attachments` metadata here; counter
//! and compare-exchange results go to the session state of those features
//! (`session_counters`, `cluster_transaction`).

use crate::constants::documents::metadata;
use crate::documents::commands::batches::{
    BatchCommandResult, CommandData, CommandType, SingleNodeBatchCommand,
};
use crate::documents::session::in_memory_document_session_operations::{
    CommandSlot, SaveChangesData,
};
use crate::documents::session::{
    AdvancedSessionOperations, OptimisticConcurrencyMode, TransactionMode,
};
use crate::exceptions::{Error, Result};
use serde_json::{Map, Value};

/// Port of `BatchOperation`.
#[derive(Debug)]
pub(crate) struct BatchOperation {
    data: Option<SaveChangesData>,
    session_commands_count: usize,
    all_commands_count: usize,
}

impl BatchOperation {
    pub(crate) fn new() -> Self {
        Self {
            data: None,
            session_commands_count: 0,
            all_commands_count: 0,
        }
    }

    /// Port of `CreateRequest`: `None` when there is nothing to save.
    pub(crate) fn create_request(
        &mut self,
        session: &mut AdvancedSessionOperations,
    ) -> Result<Option<SingleNodeBatchCommand>> {
        let mut data = session.prepare_for_save_changes()?;
        self.session_commands_count = data.session_commands.len();
        let mut commands = std::mem::take(&mut data.session_commands);
        commands.append(&mut data.deferred_commands);
        if let Err(error) = validate_cluster_transaction(session, &commands) {
            session.restore_after_failed_save(&data);
            return Err(error);
        }
        self.all_commands_count = commands.len();
        if self.all_commands_count == 0 {
            return Ok(None);
        }
        if let Err(error) = session.increment_request_count() {
            session.restore_after_failed_save(&data);
            return Err(error);
        }
        session.mark_pending(&data);
        let options = session.save_changes_options.clone();
        let command = if session.transaction_mode == TransactionMode::ClusterWide {
            SingleNodeBatchCommand::cluster_wide(
                &session.conventions,
                commands,
                options,
                session.disable_atomic_document_writes_in_cluster_wide_transaction,
            )
        } else {
            let command = SingleNodeBatchCommand::new(&session.conventions, commands);
            match options {
                Some(options) => command.options(options),
                None => command,
            }
        };
        self.data = Some(data);
        Ok(Some(command))
    }

    /// Restores the session after the batch failed.
    pub(crate) fn restore(&mut self, session: &mut AdvancedSessionOperations) {
        if let Some(data) = &self.data {
            session.restore_after_failed_save(data);
        }
    }

    /// Port of `SetResult`.
    pub(crate) fn set_result(
        &mut self,
        session: &mut AdvancedSessionOperations,
        result: BatchCommandResult,
    ) -> Result<()> {
        let Some(mut data) = self.data.take() else {
            return Ok(());
        };
        session.clear_session_state_after_successful_save_changes(&mut data);
        if session.transaction_mode == TransactionMode::ClusterWide
            && result.transaction_index.unwrap_or_default() <= 0
        {
            return Err(Error::ClientVersionMismatch {
                message: format!(
                    "Cluster transaction was send to a node that is not supporting it. So it was executed ONLY on the requested node (database '{}').",
                    session.database
                ),
            });
        }
        for (index, batch_result) in result
            .results
            .iter()
            .enumerate()
            .take(self.all_commands_count)
        {
            let Value::Object(batch_result) = batch_result else {
                continue;
            };
            let command_type = command_type_of(batch_result);
            if index < self.session_commands_count {
                match command_type {
                    CommandType::Put => {
                        if let Some(CommandSlot::Put(key)) = data.slots.get(index) {
                            handle_put(session, Some(*key), batch_result)?;
                        }
                    }
                    CommandType::ForceRevisionCreation => {
                        handle_force_revision_creation(session, batch_result)?;
                    }
                    CommandType::Delete => handle_delete(session, batch_result)?,
                    CommandType::CompareExchangePut | CommandType::CompareExchangeDelete => {
                        session
                            .handle_compare_exchange_batch_result(&command_type, batch_result)?;
                    }
                    // The session's concurrency check (7.2): nothing to apply. C# counts it
                    // to find the entities of the puts after it; the slots do that here.
                    CommandType::BatchTrackChanges => {}
                    other => {
                        return Err(Error::not_supported(format!(
                            "Command '{}' is not supported.",
                            other.as_str()
                        )));
                    }
                }
            } else {
                match command_type {
                    CommandType::Put => handle_put(session, None, batch_result)?,
                    CommandType::Delete => handle_delete(session, batch_result)?,
                    CommandType::Patch => handle_patch(session, batch_result, false)?,
                    CommandType::JsonPatch => handle_patch(session, batch_result, true)?,
                    CommandType::AttachmentPut => handle_attachment_put(
                        session,
                        batch_result,
                        "AttachmentPUT",
                        ("Id", "Name", "DocumentChangeVector"),
                    )?,
                    CommandType::AttachmentDelete => handle_attachment_delete(
                        session,
                        batch_result,
                        "AttachmentDELETE",
                        (metadata::ID, "Name", "DocumentChangeVector"),
                    )?,
                    CommandType::AttachmentMove => {
                        handle_attachment_delete(
                            session,
                            batch_result,
                            "AttachmentMOVE",
                            ("Id", "Name", "DocumentChangeVector"),
                        )?;
                        handle_attachment_put(
                            session,
                            batch_result,
                            "AttachmentMOVE",
                            (
                                "DestinationId",
                                "DestinationName",
                                "DestinationDocumentChangeVector",
                            ),
                        )?;
                    }
                    CommandType::AttachmentCopy => handle_attachment_put(
                        session,
                        batch_result,
                        "AttachmentCOPY",
                        ("Id", "Name", "DocumentChangeVector"),
                    )?,
                    CommandType::Counters => session.handle_counters_batch_result(batch_result)?,
                    // Nothing to apply (C# leaves time series out of its cache: RavenDB-13474).
                    CommandType::CompareExchangePut
                    | CommandType::CompareExchangeDelete
                    | CommandType::ForceRevisionCreation
                    | CommandType::TimeSeries
                    | CommandType::TimeSeriesWithIncrements
                    | CommandType::TimeSeriesCopy
                    | CommandType::BatchPatch
                    | CommandType::BatchTrackChanges => {}
                    other => {
                        return Err(Error::not_supported(format!(
                            "Command '{}' is not supported.",
                            other.as_str()
                        )));
                    }
                }
            }
        }
        Ok(())
    }
}

/// Port of `GetCommandType`.
fn command_type_of(batch_result: &Map<String, Value>) -> CommandType {
    match batch_result.get("Type").and_then(Value::as_str) {
        Some(name) => CommandType::from(name.to_owned()),
        None => CommandType::None,
    }
}

/// Port of `ValidateClusterTransaction`.
fn validate_cluster_transaction(
    session: &AdvancedSessionOperations,
    commands: &[Box<dyn CommandData>],
) -> Result<()> {
    if session.transaction_mode != TransactionMode::ClusterWide {
        return Ok(());
    }
    if session.optimistic_concurrency_mode != OptimisticConcurrencyMode::None {
        return Err(Error::not_supported(
            "optimistic_concurrency_mode is not supported with transaction_mode set to ClusterWide",
        ));
    }
    for command in commands {
        match command.command_type() {
            CommandType::Put | CommandType::Delete => {
                if command.change_vector().is_some() {
                    return Err(Error::not_supported(format!(
                        "Optimistic concurrency for '{}' is not supported when using a cluster transaction.",
                        command.id().unwrap_or_default()
                    )));
                }
            }
            CommandType::CompareExchangeDelete | CommandType::CompareExchangePut => {}
            CommandType::BatchTrackChanges => {
                return Err(Error::not_supported(
                    "register_for_concurrency_check is not supported when using a cluster transaction.",
                ));
            }
            other => {
                return Err(Error::not_supported(format!(
                    "The command '{}' is not supported in a cluster session.",
                    other.as_str()
                )));
            }
        }
    }
    Ok(())
}

fn string_field<'a>(
    batch_result: &'a Map<String, Value>,
    command_type: &str,
    field: &str,
) -> Result<&'a str> {
    batch_result
        .get(field)
        .and_then(Value::as_str)
        .ok_or_else(|| missing_field(command_type, field))
}

/// Port of `ThrowMissingField`.
fn missing_field(command_type: &str, field: &str) -> Error {
    Error::invalid_operation(format!(
        "{command_type} response is invalid. Field '{field}' is missing."
    ))
}

/// Port of `HandlePut`: a session put updates its entity; a deferred put updates the
/// tracked entity with that id, if any.
fn handle_put(
    session: &mut AdvancedSessionOperations,
    key: Option<usize>,
    batch_result: &Map<String, Value>,
) -> Result<()> {
    let id = string_field(batch_result, "PUT", metadata::ID)?;
    let change_vector = string_field(batch_result, "PUT", metadata::CHANGE_VECTOR)?;
    let key = match key {
        Some(key) => key,
        None => match session.tracked_key(id) {
            Some(key) => key,
            None => return Ok(()),
        },
    };
    session.handle_metadata_modifications(key, batch_result, id, change_vector);
    session.invoke_after_save_changes(key);
    Ok(())
}

/// Port of `HandleDelete`.
fn handle_delete(
    session: &mut AdvancedSessionOperations,
    batch_result: &Map<String, Value>,
) -> Result<()> {
    let id = string_field(batch_result, "DELETE", "Id")?;
    session.handle_delete_result(id);
    Ok(())
}

/// Port of `HandleForceRevisionCreation`.
fn handle_force_revision_creation(
    session: &mut AdvancedSessionOperations,
    batch_result: &Map<String, Value>,
) -> Result<()> {
    let created = batch_result
        .get("RevisionCreated")
        .and_then(Value::as_bool)
        .ok_or_else(|| missing_field("ForceRevisionCreation", "RevisionCreated"))?;
    if !created {
        // No forced revision was created; nothing to update.
        return Ok(());
    }
    let id = string_field(batch_result, "ForceRevisionCreation", metadata::ID)?;
    let change_vector = string_field(
        batch_result,
        "ForceRevisionCreation",
        metadata::CHANGE_VECTOR,
    )?;
    let Some(key) = session.tracked_key(id) else {
        return Ok(());
    };
    session.handle_metadata_modifications(key, batch_result, id, change_vector);
    session.invoke_after_save_changes(key);
    Ok(())
}

/// Port of `HandlePatch` and `HandleJsonPatch`.
fn handle_patch(
    session: &mut AdvancedSessionOperations,
    batch_result: &Map<String, Value>,
    json_patch: bool,
) -> Result<()> {
    let command_type = if json_patch { "JsonPatch" } else { "PATCH" };
    let status = string_field(batch_result, command_type, "PatchStatus")?;
    let applies = if json_patch {
        status.eq_ignore_ascii_case("Patched")
    } else {
        status.eq_ignore_ascii_case("Created") || status.eq_ignore_ascii_case("Patched")
    };
    if !applies {
        return Ok(());
    }
    let Some(document) = batch_result
        .get("ModifiedDocument")
        .filter(|d| d.is_object())
    else {
        return Ok(());
    };
    let id = string_field(batch_result, command_type, "Id")?;
    if session.tracked_key(id).is_none() {
        return Ok(());
    }
    let change_vector = string_field(batch_result, command_type, "ChangeVector")?;
    let last_modified = batch_result.get("LastModified");
    session.handle_patch_result(id, document.clone(), change_vector, last_modified);
    Ok(())
}

/// The fields of an attachment result: the document id, the attachment name and the
/// document's new change vector.
type AttachmentFields = (&'static str, &'static str, &'static str);

/// Port of `HandleAttachmentPutInternal`: adds the attachment to the tracked document's
/// `@attachments`.
fn handle_attachment_put(
    session: &mut AdvancedSessionOperations,
    batch_result: &Map<String, Value>,
    command_type: &str,
    (id_field, name_field, change_vector_field): AttachmentFields,
) -> Result<()> {
    let id = string_field(batch_result, command_type, id_field)?;
    let Some(info) = session.info_by_id_mut(id) else {
        return Ok(());
    };
    let details = serde_json::json!({
        "ChangeVector": string_field(batch_result, command_type, "ChangeVector")?,
        "ContentType": string_field(batch_result, command_type, "ContentType")?,
        "Hash": string_field(batch_result, command_type, "Hash")?,
        "Name": string_field(batch_result, command_type, name_field)?,
        "Size": batch_result
            .get("Size")
            .and_then(Value::as_i64)
            .ok_or_else(|| missing_field(command_type, "Size"))?,
    });
    if let Some(change_vector) = batch_result
        .get(change_vector_field)
        .and_then(Value::as_str)
    {
        info.change_vector = Some(change_vector.to_owned());
    }
    let attachments = info
        .metadata
        .entry(metadata::ATTACHMENTS.to_owned())
        .or_insert_with(|| Value::Array(Vec::new()));
    if !attachments.is_array() {
        *attachments = Value::Array(Vec::new());
    }
    if let Value::Array(attachments) = attachments {
        attachments.push(details);
    }
    apply_metadata_modifications(info);
    Ok(())
}

/// Port of `HandleAttachmentDeleteInternal`: removes the attachment from the tracked
/// document's `@attachments`.
fn handle_attachment_delete(
    session: &mut AdvancedSessionOperations,
    batch_result: &Map<String, Value>,
    command_type: &str,
    (id_field, name_field, change_vector_field): AttachmentFields,
) -> Result<()> {
    let id = string_field(batch_result, command_type, id_field)?;
    let Some(info) = session.info_by_id_mut(id) else {
        return Ok(());
    };
    if let Some(change_vector) = batch_result
        .get(change_vector_field)
        .and_then(Value::as_str)
    {
        info.change_vector = Some(change_vector.to_owned());
    }
    let has_attachments = info
        .metadata
        .get(metadata::ATTACHMENTS)
        .and_then(Value::as_array)
        .is_some_and(|attachments| !attachments.is_empty());
    if !has_attachments {
        return Ok(());
    }
    let name = string_field(batch_result, command_type, name_field)?.to_owned();
    if let Some(Value::Array(attachments)) = info.metadata.get_mut(metadata::ATTACHMENTS) {
        attachments.retain(|attachment| {
            attachment.get("Name").and_then(Value::as_str) != Some(name.as_str())
        });
    }
    apply_metadata_modifications(info);
    Ok(())
}

/// Port of `ApplyMetadataModifications`: the metadata, with the document's change vector, is
/// written into the document snapshot too, so the change doesn't count as an entity change.
fn apply_metadata_modifications(info: &mut crate::documents::session::document_info::DocumentInfo) {
    if let Some(change_vector) = &info.change_vector {
        info.metadata.insert(
            metadata::CHANGE_VECTOR.to_owned(),
            Value::String(change_vector.clone()),
        );
    }
    if let Some(Value::Object(document)) = &mut info.document {
        document.insert(
            metadata::KEY.to_owned(),
            Value::Object(info.metadata.clone()),
        );
    }
}
