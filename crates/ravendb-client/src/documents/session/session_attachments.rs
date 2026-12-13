//! Port of the session's attachments: `DocumentSessionAttachmentsBase.cs`,
//! `DocumentSessionAttachmentsAsync.cs`, `DocumentSessionAttachments.cs` (the sync twin,
//! merged) and `IAttachmentsSessionOperations*.cs`.
//!
//! Stores, deletes, renames, moves and copies are deferred: they are sent with the next
//! `save_changes`, in its batch, and their results update the tracked documents'
//! `@attachments` metadata (`BatchOperation.HandleAttachment*`, in
//! [`batch_operation`](super::operations::batch_operation)). Reads go to the server at once.
//!
//! Content to store is bytes or a stream ([`AttachmentContent`]). A stream is handed to the
//! batch as it is and read while `save_changes` sends it.
//!
//! Methods taking a document id have `_for` twins taking a tracked entity's [`Doc`] handle
//! (C#'s `object entity` overloads).

use super::in_memory_document_session_operations::id_key;
use super::{AdvancedSessionOperations, Doc};
use crate::documents::attachments::AttachmentType;
use crate::documents::commands::HeadAttachmentCommand;
use crate::documents::commands::batches::{
    CommandType, CopyAttachmentCommandData, DeleteAttachmentCommandData, MoveAttachmentCommandData,
    PutAttachmentCommandData,
};
use crate::documents::operations::attachments::{
    AttachmentContent, AttachmentName, AttachmentRequest, AttachmentResult, AttachmentsEnumerator,
    GetAttachmentCommand, GetAttachmentsCommand, RemoteAttachmentParameters,
    StoreAttachmentParameters,
};
use crate::exceptions::{Error, Result};
use crate::http::{RavenCommand, StreamBody};
use serde_json::Value;
use std::fmt;
use std::sync::Arc;
use tokio::io::AsyncRead;

impl AdvancedSessionOperations {
    /// Port of `Advanced.Attachments`: the attachments of documents, stored and changed with
    /// the session's next `save_changes`.
    pub fn attachments(&mut self) -> AttachmentsSessionOperations<'_> {
        AttachmentsSessionOperations { session: self }
    }
}

/// Port of `IAttachmentsSessionOperationsAsync` (and the sync twin): from
/// [`AdvancedSessionOperations::attachments`].
///
/// ```no_run
/// # use ravendb_client::Document;
/// # use serde::{Deserialize, Serialize};
/// # #[derive(Serialize, Deserialize, Document)]
/// # struct User { #[serde(default)] id: Option<String>, name: String }
/// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// let mut session = store.open_session()?;
/// let user = session.store(User { id: None, name: "John".into() }).await?;
/// session
///     .advanced()
///     .attachments()
///     .store_for(&user, "photo.png", &b"\x89PNG..."[..], Some("image/png"))?;
/// session.save_changes().await?;
///
/// let names = session.advanced().attachments().names(&user)?;
/// assert_eq!(names[0].name, "photo.png");
/// let id = user.id().unwrap();
/// if let Some(photo) = session.advanced().attachments().get(&id, "photo.png").await? {
///     let content = photo.stream.bytes().await?;
///     assert_eq!(content.len() as i64, photo.details.size);
/// }
/// # Ok(()) }
/// ```
pub struct AttachmentsSessionOperations<'s> {
    session: &'s mut AdvancedSessionOperations,
}

impl fmt::Debug for AttachmentsSessionOperations<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AttachmentsSessionOperations")
            .finish_non_exhaustive()
    }
}

/// C#'s `ArgumentNullException` for a blank argument.
fn require(value: &str, parameter: &str) -> Result<()> {
    if value.trim().is_empty() {
        return Err(Error::invalid_argument(format!(
            "Value cannot be null. (Parameter '{parameter}')"
        )));
    }
    Ok(())
}

/// Port of `ThrowOtherDeferredCommandException`.
fn other_deferred_command(id: &str, name: &str, operation: &str, previous: &str) -> Error {
    Error::invalid_operation(format!(
        "Can't {operation} attachment '{name}' of document '{id}', there is a deferred command registered to {previous} an attachment with '{name}' name."
    ))
}

/// Port of `ThrowDocumentAlreadyDeleted`.
fn document_already_deleted(
    id: &str,
    name: &str,
    operation: &str,
    destination_id: Option<&str>,
    deleted_id: &str,
) -> Error {
    let destination = destination_id
        .map(|destination| format!(" to '{destination}'"))
        .unwrap_or_default();
    Error::invalid_operation(format!(
        "Can't {operation} attachment '{name}' of document '{id}'{destination}', the document '{deleted_id}' was already deleted in this session."
    ))
}

impl AttachmentsSessionOperations<'_> {
    /// The id of a tracked entity (C#'s `ThrowEntityNotInSessionOrMissingId`).
    fn id_of<T>(&self, doc: &Doc<T>) -> Result<String> {
        match self.session.documents_by_entity.get(&doc.key()) {
            Some(info) => Ok(info.id.clone()),
            None => Err(Error::invalid_argument(format!(
                "{} is not associated with the session. Use documentId instead or track the entity in the session. (Parameter 'entity')",
                std::any::type_name::<T>()
            ))),
        }
    }

    fn has_deferred(&self, id: &str, command_type: CommandType, name: Option<&str>) -> bool {
        self.session.deferred_commands_dictionary.contains_key(&(
            id.to_owned(),
            command_type,
            name.map(str::to_owned),
        ))
    }

    /// Whether the session deleted the document with this id (C#'s `DeletedEntities`).
    fn is_deleted_in_session(&self, id: &str) -> bool {
        self.session
            .documents_by_id
            .get(&id_key(id))
            .and_then(|key| self.session.documents_by_entity.get(key))
            .is_some_and(|info| info.deleted)
    }

    /// Port of `GetNames(entity)`: the attachments of a tracked entity, from its
    /// `@attachments` metadata (as of its last load or save).
    pub fn names<T>(&self, doc: &Doc<T>) -> Result<Vec<AttachmentName>> {
        let Some(info) = self.session.documents_by_entity.get(&doc.key()) else {
            return Err(Error::invalid_argument(format!(
                "{} is not associated with the session. You need to track the entity in the session. (Parameter 'entity')",
                std::any::type_name::<T>()
            )));
        };
        let Some(Value::Array(attachments)) = info
            .metadata
            .get(crate::constants::documents::metadata::ATTACHMENTS)
        else {
            return Ok(Vec::new());
        };
        attachments
            .iter()
            .map(|attachment| {
                serde_json::from_value(attachment.clone())
                    .map_err(|e| Error::deserialization("AttachmentName", e))
            })
            .collect()
    }

    /// Port of `Store(documentId, name, stream, contentType)`: stores `content` as the
    /// attachment `name` of the document on the next `save_changes`.
    ///
    /// `content` is bytes (`Vec<u8>`, [`Bytes`](bytes::Bytes), `&'static [u8]`, `String`) or
    /// a [`StreamBody`]. A stream is not read here: `save_changes` reads it while it sends
    /// the batch, so the content is never held in memory as a whole.
    ///
    /// ```no_run
    /// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
    /// use ravendb_client::http::StreamBody;
    ///
    /// let mut session = store.open_session()?;
    /// let video = tokio::fs::File::open("intro.mp4").await.expect("the file");
    /// let mut attachments = session.advanced().attachments();
    /// attachments.store("users/1", "intro.mp4", StreamBody::from_reader(video), Some("video/mp4"))?;
    /// attachments.store("users/1", "notes.txt", "from memory", Some("text/plain"))?;
    /// session.save_changes().await?;
    /// # Ok(()) }
    /// ```
    ///
    /// C# takes a seekable stream and rewinds it for every attempt. A [`StreamBody`] is read
    /// once: each attachment needs its own stream, and once `save_changes` started reading
    /// one, the batch can't be sent again. A retry on another node, or another
    /// `save_changes` after a failed one, then fails with [`Error::InvalidOperation`]
    /// instead of storing a truncated attachment (see
    /// [`SingleNodeBatchCommand`](crate::documents::commands::batches::SingleNodeBatchCommand)).
    /// Store bytes when the save must survive a failover.
    ///
    /// Fails with [`Error::InvalidOperation`] when the session deleted the document or has
    /// another deferred command for this attachment (a delete, store or rename), and when
    /// the stream was already sent with another request.
    pub fn store(
        &mut self,
        document_id: &str,
        name: &str,
        content: impl Into<AttachmentContent>,
        content_type: Option<&str>,
    ) -> Result<()> {
        self.store_internal(document_id, name, content.into(), content_type, None)
    }

    /// Port of `Store(documentId, StoreAttachmentParameters)` (RavenDB 7.2): [`store`](Self::store)
    /// with the attachment's options, such as
    /// [`remote_parameters`](StoreAttachmentParameters::remote_parameters) to have the server
    /// upload it to remote storage later. The content is bytes or a [`StreamBody`], as for
    /// [`store`](Self::store): a stream is read while `save_changes` sends the batch. As in
    /// C#, the parameters' `change_vector` isn't used.
    ///
    /// ```no_run
    /// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
    /// use ravendb_client::documents::operations::attachments::{
    ///     RemoteAttachmentParameters, StoreAttachmentParameters,
    /// };
    ///
    /// let mut session = store.open_session()?;
    /// let upload_at = chrono::Utc::now() + chrono::Duration::days(30);
    /// let parameters = StoreAttachmentParameters::new("scan.pdf", b"%PDF")?
    ///     .content_type("application/pdf")
    ///     .remote_parameters(RemoteAttachmentParameters::new("archive", upload_at)?);
    /// session
    ///     .advanced()
    ///     .attachments()
    ///     .store_with_parameters("orders/1", parameters)?;
    /// session.save_changes().await?;
    /// # Ok(()) }
    /// ```
    pub fn store_with_parameters(
        &mut self,
        document_id: &str,
        parameters: StoreAttachmentParameters,
    ) -> Result<()> {
        self.store_internal(
            document_id,
            &parameters.name,
            parameters.content,
            parameters.content_type.as_deref(),
            parameters.remote_parameters,
        )
    }

    /// Port of the internal `Store(documentId, name, stream, contentType, remoteParameters)`.
    fn store_internal(
        &mut self,
        document_id: &str,
        name: &str,
        content: AttachmentContent,
        content_type: Option<&str>,
        remote_parameters: Option<RemoteAttachmentParameters>,
    ) -> Result<()> {
        require(document_id, "documentId")?;
        require(name, "name")?;
        if self.has_deferred(document_id, CommandType::Delete, None) {
            return Err(other_deferred_command(document_id, name, "store", "delete"));
        }
        if self.has_deferred(document_id, CommandType::AttachmentPut, Some(name)) {
            return Err(other_deferred_command(document_id, name, "store", "create"));
        }
        if self.has_deferred(document_id, CommandType::AttachmentDelete, Some(name)) {
            return Err(other_deferred_command(document_id, name, "store", "delete"));
        }
        if self.has_deferred(document_id, CommandType::AttachmentMove, Some(name)) {
            return Err(other_deferred_command(document_id, name, "store", "rename"));
        }
        if self.is_deleted_in_session(document_id) {
            return Err(document_already_deleted(
                document_id,
                name,
                "store",
                None,
                document_id,
            ));
        }
        let mut command =
            PutAttachmentCommandData::new(document_id, name, content, content_type, None)?;
        if let Some(remote_parameters) = remote_parameters {
            command = command.with_remote_parameters(remote_parameters);
        }
        self.session.defer(command);
        Ok(())
    }

    /// Port of `Store(entity, name, stream, contentType)`: [`store`](Self::store) for a
    /// tracked entity.
    pub fn store_for<T>(
        &mut self,
        doc: &Doc<T>,
        name: &str,
        content: impl Into<AttachmentContent>,
        content_type: Option<&str>,
    ) -> Result<()> {
        let id = self.id_of(doc)?;
        self.store(&id, name, content, content_type)
    }

    /// Port of `Store(documentId, name, stream, contentType)` for a reader, such as an open
    /// file: [`store`](Self::store) with [`StreamBody::from_reader`]. Nothing is read now;
    /// `save_changes` reads `reader` in chunks of up to 64 KiB while it sends the batch.
    ///
    /// What [`store`](Self::store) says about streams applies: the reader is read once, so
    /// the batch can't be sent again after its first chunk was read.
    pub fn store_stream<R>(
        &mut self,
        document_id: &str,
        name: &str,
        reader: R,
        content_type: Option<&str>,
    ) -> Result<()>
    where
        R: AsyncRead + Send + 'static,
    {
        self.store(
            document_id,
            name,
            StreamBody::from_reader(reader),
            content_type,
        )
    }

    /// Port of `Delete(documentId, name)`: deletes the attachment on the next `save_changes`.
    /// Nothing happens when the session already deletes the document or the attachment.
    pub fn delete(&mut self, document_id: &str, name: &str) -> Result<()> {
        require(document_id, "documentId")?;
        require(name, "name")?;
        if self.has_deferred(document_id, CommandType::Delete, None)
            || self.has_deferred(document_id, CommandType::AttachmentDelete, Some(name))
        {
            return Ok(());
        }
        if self.is_deleted_in_session(document_id) {
            return Ok(());
        }
        if self.has_deferred(document_id, CommandType::AttachmentPut, Some(name)) {
            return Err(other_deferred_command(
                document_id,
                name,
                "delete",
                "create",
            ));
        }
        if self.has_deferred(document_id, CommandType::AttachmentMove, Some(name)) {
            return Err(other_deferred_command(
                document_id,
                name,
                "delete",
                "rename",
            ));
        }
        let command = DeleteAttachmentCommandData::new(document_id, name, None)?;
        self.session.defer(command);
        Ok(())
    }

    /// Port of `Delete(entity, name)`.
    pub fn delete_for<T>(&mut self, doc: &Doc<T>, name: &str) -> Result<()> {
        let id = self.id_of(doc)?;
        self.delete(&id, name)
    }

    /// Port of `Rename(documentId, name, newName)`: a move within the document.
    pub fn rename(&mut self, document_id: &str, name: &str, new_name: &str) -> Result<()> {
        self.move_to(document_id, name, document_id, new_name)
    }

    /// Port of `Rename(entity, name, newName)`.
    pub fn rename_for<T>(&mut self, doc: &Doc<T>, name: &str, new_name: &str) -> Result<()> {
        let id = self.id_of(doc)?;
        self.move_to(&id, name, &id, new_name)
    }

    /// Port of `Move(sourceDocumentId, sourceName, destinationDocumentId, destinationName)`:
    /// moves the attachment to another document (or name) on the next `save_changes`.
    /// Moving an attachment onto itself does nothing.
    pub fn move_to(
        &mut self,
        source_document_id: &str,
        source_name: &str,
        destination_document_id: &str,
        destination_name: &str,
    ) -> Result<()> {
        require(source_document_id, "sourceDocumentId")?;
        require(source_name, "sourceName")?;
        require(destination_document_id, "destinationDocumentId")?;
        require(destination_name, "destinationName")?;
        if source_document_id.eq_ignore_ascii_case(destination_document_id)
            && source_name == destination_name
        {
            return Ok(());
        }
        self.check_transfer(
            "move",
            "rename",
            source_document_id,
            source_name,
            destination_document_id,
            destination_name,
        )?;
        let command = MoveAttachmentCommandData::new(
            source_document_id,
            source_name,
            destination_document_id,
            destination_name,
            None,
        )?;
        self.session.defer(command);
        Ok(())
    }

    /// Port of `Move(sourceEntity, sourceName, destinationEntity, destinationName)`.
    pub fn move_for<S, D>(
        &mut self,
        source: &Doc<S>,
        source_name: &str,
        destination: &Doc<D>,
        destination_name: &str,
    ) -> Result<()> {
        let source_id = self.id_of(source)?;
        let destination_id = self.id_of(destination)?;
        self.move_to(&source_id, source_name, &destination_id, destination_name)
    }

    /// Port of `Copy(sourceDocumentId, sourceName, destinationDocumentId, destinationName)`:
    /// copies the attachment to another document (or name) on the next `save_changes`.
    /// Copying an attachment onto itself does nothing.
    pub fn copy(
        &mut self,
        source_document_id: &str,
        source_name: &str,
        destination_document_id: &str,
        destination_name: &str,
    ) -> Result<()> {
        require(source_document_id, "sourceDocumentId")?;
        require(source_name, "sourceName")?;
        require(destination_document_id, "destinationDocumentId")?;
        require(destination_name, "destinationName")?;
        if source_document_id.eq_ignore_ascii_case(destination_document_id)
            && source_name == destination_name
        {
            return Ok(());
        }
        self.check_transfer(
            "copy",
            "copy",
            source_document_id,
            source_name,
            destination_document_id,
            destination_name,
        )?;
        let command = CopyAttachmentCommandData::new(
            source_document_id,
            source_name,
            destination_document_id,
            destination_name,
            None,
        )?;
        self.session.defer(command);
        Ok(())
    }

    /// Port of `Copy(sourceEntity, sourceName, destinationEntity, destinationName)`.
    pub fn copy_for<S, D>(
        &mut self,
        source: &Doc<S>,
        source_name: &str,
        destination: &Doc<D>,
        destination_name: &str,
    ) -> Result<()> {
        let source_id = self.id_of(source)?;
        let destination_id = self.id_of(destination)?;
        self.copy(&source_id, source_name, &destination_id, destination_name)
    }

    /// The checks `Move` and `Copy` share. `operation` names the operation in the deleted
    /// document error, `verb` in the deferred command errors (C# says "rename" for moves).
    fn check_transfer(
        &self,
        operation: &str,
        verb: &str,
        source_id: &str,
        source_name: &str,
        destination_id: &str,
        destination_name: &str,
    ) -> Result<()> {
        if self.is_deleted_in_session(source_id) {
            return Err(document_already_deleted(
                source_id,
                source_name,
                operation,
                Some(destination_id),
                source_id,
            ));
        }
        if self.is_deleted_in_session(destination_id) {
            return Err(document_already_deleted(
                source_id,
                source_name,
                operation,
                Some(destination_id),
                destination_id,
            ));
        }
        if self.has_deferred(source_id, CommandType::AttachmentDelete, Some(source_name)) {
            return Err(other_deferred_command(
                source_id,
                source_name,
                verb,
                "delete",
            ));
        }
        if self.has_deferred(source_id, CommandType::AttachmentMove, Some(source_name)) {
            return Err(other_deferred_command(
                source_id,
                source_name,
                verb,
                "rename",
            ));
        }
        // C#'s move reports the destination name with the source document; its copy reports
        // the destination document.
        let reported = if operation == "move" {
            source_id
        } else {
            destination_id
        };
        if self.has_deferred(
            destination_id,
            CommandType::AttachmentDelete,
            Some(destination_name),
        ) {
            return Err(other_deferred_command(
                reported,
                destination_name,
                verb,
                "delete",
            ));
        }
        if self.has_deferred(
            destination_id,
            CommandType::AttachmentMove,
            Some(destination_name),
        ) {
            return Err(other_deferred_command(
                reported,
                destination_name,
                verb,
                "rename",
            ));
        }
        Ok(())
    }

    /// Port of `ExistsAsync(documentId, name)`: whether the document has the attachment (a
    /// `HEAD` request, counted as a session request).
    pub async fn exists(&mut self, document_id: &str, name: &str) -> Result<bool> {
        let mut command = HeadAttachmentCommand::new(document_id, name, None)?;
        self.session.increment_request_count()?;
        let executor = Arc::clone(&self.session.request_executor);
        executor
            .execute(&mut command, Some(&self.session.session_info))
            .await?;
        Ok(command.into_result().is_some())
    }

    /// Runs a get-attachment command, counted as a session request.
    async fn get_attachment(
        &mut self,
        mut command: GetAttachmentCommand,
    ) -> Result<Option<AttachmentResult>> {
        self.session.increment_request_count()?;
        let executor = Arc::clone(&self.session.request_executor);
        executor
            .execute(&mut command, Some(&self.session.session_info))
            .await?;
        Ok(command.into_result())
    }

    /// Port of `GetAsync(documentId, name)`: the attachment's details and content (streamed
    /// from the server), `None` if there is no such attachment.
    pub async fn get(&mut self, document_id: &str, name: &str) -> Result<Option<AttachmentResult>> {
        let command = GetAttachmentCommand::new(
            document_id,
            name,
            AttachmentType::Document,
            None,
            None,
            None,
        )?;
        self.get_attachment(command).await
    }

    /// Port of `GetAsync(entity, name)`.
    pub async fn get_for<T>(
        &mut self,
        doc: &Doc<T>,
        name: &str,
    ) -> Result<Option<AttachmentResult>> {
        let id = self.id_of(doc)?;
        self.get(&id, name).await
    }

    /// Port of `GetRangeAsync(documentId, name, from, to)`: part of the content, from byte
    /// `from` to byte `to`, both inclusive (an HTTP `Range` header; see
    /// [`GetAttachmentOperation::range`](crate::documents::operations::attachments::GetAttachmentOperation::range)).
    pub async fn get_range(
        &mut self,
        document_id: &str,
        name: &str,
        from: Option<u64>,
        to: Option<u64>,
    ) -> Result<Option<AttachmentResult>> {
        let command =
            GetAttachmentCommand::new(document_id, name, AttachmentType::Document, None, from, to)?;
        self.get_attachment(command).await
    }

    /// Port of `GetRangeAsync(entity, name, from, to)`.
    pub async fn get_range_for<T>(
        &mut self,
        doc: &Doc<T>,
        name: &str,
        from: Option<u64>,
        to: Option<u64>,
    ) -> Result<Option<AttachmentResult>> {
        let id = self.id_of(doc)?;
        self.get_range(&id, name, from, to).await
    }

    /// Port of `GetRevisionAsync(documentId, name, changeVector)`: the attachment as it was
    /// in the revision with this change vector.
    pub async fn get_revision(
        &mut self,
        document_id: &str,
        name: &str,
        change_vector: &str,
    ) -> Result<Option<AttachmentResult>> {
        let command = GetAttachmentCommand::new(
            document_id,
            name,
            AttachmentType::Revision,
            Some(change_vector),
            None,
            None,
        )?;
        self.get_attachment(command).await
    }

    /// Port of `GetAsync(IEnumerable<AttachmentRequest>)`: several attachments in one
    /// request, read one at a time from the returned enumerator. As in C#, this request
    /// isn't counted against the session's request limit.
    pub async fn get_many<I>(&mut self, attachments: I) -> Result<AttachmentsEnumerator>
    where
        I: IntoIterator<Item = AttachmentRequest>,
    {
        let mut command =
            GetAttachmentsCommand::new(attachments.into_iter().collect(), AttachmentType::Document);
        let executor = Arc::clone(&self.session.request_executor);
        executor
            .execute(&mut command, Some(&self.session.session_info))
            .await?;
        Ok(command.into_result())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::documents::session::DocumentSession;

    fn session() -> DocumentSession {
        let store = crate::DocumentStore::builder()
            .urls(["http://127.0.0.1:1"])
            .database("db")
            .initialize()
            .expect("store");
        store.open_session().expect("session")
    }

    #[test]
    fn deferred_commands_conflict_like_csharp() {
        let mut session = session();
        let mut attachments = session.advanced().attachments();
        attachments
            .store("users/1", "a.txt", &b"a"[..], None)
            .unwrap();
        let error = attachments
            .store("users/1", "a.txt", &b"b"[..], None)
            .unwrap_err();
        assert!(
            error.to_string().contains(
                "there is a deferred command registered to create an attachment with 'a.txt' name"
            ),
            "{error}"
        );
        let error = attachments.delete("users/1", "a.txt").unwrap_err();
        assert!(
            error.to_string().contains("Can't delete attachment"),
            "{error}"
        );
        let error = attachments.rename("users/1", "a.txt", "b.txt");
        assert!(
            error.is_ok(),
            "a rename of a stored attachment is allowed, as in C#"
        );

        let mut attachments = session.advanced().attachments();
        attachments.delete("users/2", "x").unwrap();
        // A second delete is a no-op.
        attachments.delete("users/2", "x").unwrap();
        let error = attachments
            .store("users/2", "x", &b"x"[..], None)
            .unwrap_err();
        assert!(
            error.to_string().contains("registered to delete"),
            "{error}"
        );
        let error = attachments
            .move_to("users/2", "x", "users/3", "y")
            .unwrap_err();
        assert!(
            error.to_string().contains("Can't rename attachment 'x'"),
            "{error}"
        );
        let error = attachments
            .copy("users/2", "x", "users/3", "y")
            .unwrap_err();
        assert!(
            error.to_string().contains("Can't copy attachment 'x'"),
            "{error}"
        );
        // Onto itself: nothing to do.
        attachments.copy("users/4", "x", "USERS/4", "x").unwrap();
        attachments.move_to("users/4", "x", "users/4", "x").unwrap();
        assert_eq!(session.advanced().deferred_commands_count(), 3);
    }

    #[test]
    fn blank_arguments_are_rejected() {
        let mut session = session();
        let mut attachments = session.advanced().attachments();
        assert!(matches!(
            attachments.store(" ", "a", &b""[..], None),
            Err(Error::InvalidArgument { .. })
        ));
        assert!(matches!(
            attachments.delete("users/1", ""),
            Err(Error::InvalidArgument { .. })
        ));
        assert!(matches!(
            attachments.move_to("users/1", "a", "", "b"),
            Err(Error::InvalidArgument { .. })
        ));
    }

    #[test]
    fn streams_are_deferred_unread() {
        let mut session = session();
        let body = StreamBody::from_reader(&b"streamed content"[..]);
        let mut attachments = session.advanced().attachments();
        attachments
            .store("users/1", "a.txt", body.clone(), Some("text/plain"))
            .unwrap();
        attachments
            .store_stream("users/1", "b.txt", &b"from a reader"[..], None)
            .unwrap();
        assert!(!body.is_consumed());
        assert_eq!(session.advanced().deferred_commands_count(), 2);

        // A stream that a request already took is refused when it is stored.
        assert!(body.take().is_some());
        let error = session
            .advanced()
            .attachments()
            .store("users/2", "a.txt", body, None)
            .unwrap_err();
        assert!(matches!(error, Error::InvalidOperation { .. }));
        assert!(
            error
                .to_string()
                .starts_with("It is forbidden to re-use the same stream"),
            "{error}"
        );
        assert_eq!(session.advanced().deferred_commands_count(), 2);
    }
}
