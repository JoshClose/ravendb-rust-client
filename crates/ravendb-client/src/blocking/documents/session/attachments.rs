//! Attachments in the blocking session: [`AttachmentsSessionOperations`].

use super::AdvancedSessionOperations;
use crate::blocking::documents::bulk_insert::reader_body;
use crate::blocking::documents::operations::attachments::{
    AttachmentResult, AttachmentsEnumerator,
};
use crate::blocking::runtime::Runtime;
use crate::documents::operations::attachments::{
    AttachmentContent, AttachmentName, AttachmentRequest,
    AttachmentResult as AsyncAttachmentResult, StoreAttachmentParameters,
};
use crate::documents::session::{
    AttachmentsSessionOperations as AsyncAttachmentsSessionOperations, Doc,
};
use crate::exceptions::Result;
use std::fmt;
use std::io::Read;

/// The blocking form of [`crate::documents::session::AttachmentsSessionOperations`]: from
/// [`AdvancedSessionOperations::attachments`]. Stores, deletes, renames, moves and copies are
/// recorded and sent with `save_changes`; reads run right away.
///
/// ```no_run
/// # use std::io::Read;
/// # fn demo(store: ravendb_client::blocking::DocumentStore) -> ravendb_client::Result<()> {
/// let mut session = store.open_session()?;
/// session
///     .advanced()
///     .attachments()
///     .store("users/1", "photo.png", vec![0x89, b'P', b'N', b'G'], Some("image/png"))?;
/// session.save_changes()?;
///
/// if let Some(attachment) = session.advanced().attachments().get("users/1", "photo.png")? {
///     let bytes = attachment.stream.bytes()?;
/// }
/// # Ok(()) }
/// ```
pub struct AttachmentsSessionOperations<'s> {
    inner: AsyncAttachmentsSessionOperations<'s>,
    runtime: &'s Runtime,
}

impl fmt::Debug for AttachmentsSessionOperations<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.inner, f)
    }
}

impl AttachmentsSessionOperations<'_> {
    fn result(&self, result: Option<AsyncAttachmentResult>) -> Option<AttachmentResult> {
        result.map(|result| AttachmentResult::new(result, self.runtime.clone()))
    }

    /// Same as [`names`](AsyncAttachmentsSessionOperations::names) in the async API.
    pub fn names<T>(&self, doc: &Doc<T>) -> Result<Vec<AttachmentName>> {
        self.inner.names(doc)
    }

    /// Same as [`store`](AsyncAttachmentsSessionOperations::store) in the async API: content
    /// from memory, or a [`StreamBody`](crate::http::StreamBody) that `save_changes` reads
    /// while it sends the batch. For a [`Read`], use [`store_stream`](Self::store_stream).
    pub fn store(
        &mut self,
        document_id: &str,
        name: &str,
        content: impl Into<AttachmentContent>,
        content_type: Option<&str>,
    ) -> Result<()> {
        self.inner.store(document_id, name, content, content_type)
    }

    /// Same as [`store_for`](AsyncAttachmentsSessionOperations::store_for) in the async API.
    pub fn store_for<T>(
        &mut self,
        doc: &Doc<T>,
        name: &str,
        content: impl Into<AttachmentContent>,
        content_type: Option<&str>,
    ) -> Result<()> {
        self.inner.store_for(doc, name, content, content_type)
    }

    /// The blocking form of
    /// [`store_stream`](AsyncAttachmentsSessionOperations::store_stream): records an
    /// attachment whose content `save_changes` reads from `reader` while it sends the batch
    /// (on the runtime's blocking threads, in chunks of up to 64 KiB). Nothing is read now,
    /// and the content is never held in memory as a whole.
    ///
    /// ```no_run
    /// # fn demo(store: ravendb_client::blocking::DocumentStore) -> ravendb_client::Result<()> {
    /// let mut session = store.open_session()?;
    /// let video = std::fs::File::open("intro.mp4").expect("the file");
    /// session
    ///     .advanced()
    ///     .attachments()
    ///     .store_stream("users/1", "intro.mp4", video, Some("video/mp4"))?;
    /// session.save_changes()?;
    /// # Ok(()) }
    /// ```
    ///
    /// The reader is read once: once `save_changes` started reading it, the batch can't be
    /// sent again (to another node, or by another `save_changes` after a failed one), which
    /// fails with [`Error::InvalidOperation`](crate::Error::InvalidOperation). Store bytes
    /// when the save must survive a failover.
    pub fn store_stream<R>(
        &mut self,
        document_id: &str,
        name: &str,
        reader: R,
        content_type: Option<&str>,
    ) -> Result<()>
    where
        R: Read + Send + 'static,
    {
        self.inner
            .store(document_id, name, reader_body(reader), content_type)
    }

    /// Same as
    /// [`store_with_parameters`](AsyncAttachmentsSessionOperations::store_with_parameters)
    /// in the async API (RavenDB 7.2: remote attachments). The parameters' content is bytes
    /// or a [`StreamBody`](crate::http::StreamBody), which `save_changes` reads while it sends
    /// the batch.
    pub fn store_with_parameters(
        &mut self,
        document_id: &str,
        parameters: StoreAttachmentParameters,
    ) -> Result<()> {
        self.inner.store_with_parameters(document_id, parameters)
    }

    /// Same as [`delete`](AsyncAttachmentsSessionOperations::delete) in the async API.
    pub fn delete(&mut self, document_id: &str, name: &str) -> Result<()> {
        self.inner.delete(document_id, name)
    }

    /// Same as [`delete_for`](AsyncAttachmentsSessionOperations::delete_for) in the async API.
    pub fn delete_for<T>(&mut self, doc: &Doc<T>, name: &str) -> Result<()> {
        self.inner.delete_for(doc, name)
    }

    /// Same as [`rename`](AsyncAttachmentsSessionOperations::rename) in the async API.
    pub fn rename(&mut self, document_id: &str, name: &str, new_name: &str) -> Result<()> {
        self.inner.rename(document_id, name, new_name)
    }

    /// Same as [`rename_for`](AsyncAttachmentsSessionOperations::rename_for) in the async API.
    pub fn rename_for<T>(&mut self, doc: &Doc<T>, name: &str, new_name: &str) -> Result<()> {
        self.inner.rename_for(doc, name, new_name)
    }

    /// Same as [`move_to`](AsyncAttachmentsSessionOperations::move_to) in the async API.
    pub fn move_to(
        &mut self,
        source_document_id: &str,
        source_name: &str,
        destination_document_id: &str,
        destination_name: &str,
    ) -> Result<()> {
        self.inner.move_to(
            source_document_id,
            source_name,
            destination_document_id,
            destination_name,
        )
    }

    /// Same as [`move_for`](AsyncAttachmentsSessionOperations::move_for) in the async API.
    pub fn move_for<S, D>(
        &mut self,
        source: &Doc<S>,
        source_name: &str,
        destination: &Doc<D>,
        destination_name: &str,
    ) -> Result<()> {
        self.inner
            .move_for(source, source_name, destination, destination_name)
    }

    /// Same as [`copy`](AsyncAttachmentsSessionOperations::copy) in the async API.
    pub fn copy(
        &mut self,
        source_document_id: &str,
        source_name: &str,
        destination_document_id: &str,
        destination_name: &str,
    ) -> Result<()> {
        self.inner.copy(
            source_document_id,
            source_name,
            destination_document_id,
            destination_name,
        )
    }

    /// Same as [`copy_for`](AsyncAttachmentsSessionOperations::copy_for) in the async API.
    pub fn copy_for<S, D>(
        &mut self,
        source: &Doc<S>,
        source_name: &str,
        destination: &Doc<D>,
        destination_name: &str,
    ) -> Result<()> {
        self.inner
            .copy_for(source, source_name, destination, destination_name)
    }

    /// Same as [`exists`](AsyncAttachmentsSessionOperations::exists) in the async API.
    pub fn exists(&mut self, document_id: &str, name: &str) -> Result<bool> {
        self.runtime.block_on(self.inner.exists(document_id, name))
    }

    /// Same as [`get`](AsyncAttachmentsSessionOperations::get) in the async API: the
    /// attachment, its content readable with [`std::io::Read`], or `None` if it doesn't exist.
    pub fn get(&mut self, document_id: &str, name: &str) -> Result<Option<AttachmentResult>> {
        let result = self.runtime.block_on(self.inner.get(document_id, name))?;
        Ok(self.result(result))
    }

    /// Same as [`get_for`](AsyncAttachmentsSessionOperations::get_for) in the async API.
    pub fn get_for<T>(&mut self, doc: &Doc<T>, name: &str) -> Result<Option<AttachmentResult>> {
        let result = self.runtime.block_on(self.inner.get_for(doc, name))?;
        Ok(self.result(result))
    }

    /// Same as [`get_range`](AsyncAttachmentsSessionOperations::get_range) in the async API.
    pub fn get_range(
        &mut self,
        document_id: &str,
        name: &str,
        from: Option<u64>,
        to: Option<u64>,
    ) -> Result<Option<AttachmentResult>> {
        let result = self
            .runtime
            .block_on(self.inner.get_range(document_id, name, from, to))?;
        Ok(self.result(result))
    }

    /// Same as [`get_range_for`](AsyncAttachmentsSessionOperations::get_range_for) in the
    /// async API.
    pub fn get_range_for<T>(
        &mut self,
        doc: &Doc<T>,
        name: &str,
        from: Option<u64>,
        to: Option<u64>,
    ) -> Result<Option<AttachmentResult>> {
        let result = self
            .runtime
            .block_on(self.inner.get_range_for(doc, name, from, to))?;
        Ok(self.result(result))
    }

    /// Same as [`get_revision`](AsyncAttachmentsSessionOperations::get_revision) in the async
    /// API.
    pub fn get_revision(
        &mut self,
        document_id: &str,
        name: &str,
        change_vector: &str,
    ) -> Result<Option<AttachmentResult>> {
        let result =
            self.runtime
                .block_on(self.inner.get_revision(document_id, name, change_vector))?;
        Ok(self.result(result))
    }

    /// Same as [`get_many`](AsyncAttachmentsSessionOperations::get_many) in the async API:
    /// the attachments as an [`Iterator`], their contents read one at a time.
    pub fn get_many<I>(&mut self, attachments: I) -> Result<AttachmentsEnumerator>
    where
        I: IntoIterator<Item = AttachmentRequest>,
    {
        let enumerator = self.runtime.block_on(self.inner.get_many(attachments))?;
        Ok(AttachmentsEnumerator::new(enumerator, self.runtime.clone()))
    }
}

/// Attachments.
impl AdvancedSessionOperations {
    /// Same as
    /// [`attachments`](crate::documents::session::AdvancedSessionOperations::attachments) in
    /// the async API.
    pub fn attachments(&mut self) -> AttachmentsSessionOperations<'_> {
        let (inner, runtime) = self.parts();
        AttachmentsSessionOperations {
            inner: inner.advanced().attachments(),
            runtime,
        }
    }
}
