//! The blocking forms of the attachment results that hold a stream:
//! [`AttachmentResult`], [`AttachmentStream`] and [`AttachmentsEnumerator`].

use crate::blocking::DocumentStore;
use crate::blocking::runtime::Runtime;
use crate::documents::operations::attachments::{
    AttachmentDetails, AttachmentEnumeratorResult, AttachmentResult as AsyncAttachmentResult,
    AttachmentStream as AsyncAttachmentStream, AttachmentsEnumerator as AsyncAttachmentsEnumerator,
};
use crate::exceptions::Result;
use bytes::Bytes;
use futures_util::StreamExt;
use std::fmt;
use std::io;
use tokio::io::AsyncReadExt;

/// The blocking form of [`crate::documents::operations::attachments::AttachmentResult`]: an
/// attachment's details and its content, read while it arrives.
#[derive(Debug)]
#[non_exhaustive]
pub struct AttachmentResult {
    /// The attachment's details, read from the response headers.
    pub details: AttachmentDetails,
    /// The content.
    pub stream: AttachmentStream,
}

impl AttachmentResult {
    pub(crate) fn new(result: AsyncAttachmentResult, runtime: Runtime) -> Self {
        Self {
            details: result.details,
            stream: AttachmentStream {
                inner: result.stream,
                runtime,
            },
        }
    }

    /// The blocking form of an attachment the async API read, such as the result of sending
    /// a [`GetAttachmentOperation`](crate::documents::operations::attachments::GetAttachmentOperation)
    /// through [`OperationExecutor::send`](super::OperationExecutor::send). Its content is read
    /// on `store`'s runtime, which must be the runtime that sent the request.
    pub fn from_async(result: AsyncAttachmentResult, store: &DocumentStore) -> Self {
        Self::new(result, store.runtime().clone())
    }
}

/// The blocking form of [`crate::documents::operations::attachments::AttachmentStream`]: the
/// content of an attachment, read from the HTTP response while it arrives.
///
/// Read it with [`std::io::Read`], as an [`Iterator`] of chunks, or whole with
/// [`bytes`](Self::bytes). The response holds an HTTP connection until the content is read to
/// the end or the stream is dropped.
pub struct AttachmentStream {
    inner: AsyncAttachmentStream,
    runtime: Runtime,
}

impl AttachmentStream {
    /// Same as [`bytes`](AsyncAttachmentStream::bytes) in the async API: reads the rest of the
    /// content into memory.
    pub fn bytes(self) -> Result<Bytes> {
        self.runtime.block_on(self.inner.bytes())
    }
}

impl Iterator for AttachmentStream {
    type Item = Result<Bytes>;

    /// The next chunk of the content; `None` at the end.
    fn next(&mut self) -> Option<Self::Item> {
        self.runtime.block_on(self.inner.next())
    }
}

impl io::Read for AttachmentStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.runtime.block_on(self.inner.read(buf))
    }
}

impl fmt::Debug for AttachmentStream {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AttachmentStream").finish_non_exhaustive()
    }
}

/// The blocking form of
/// [`crate::documents::operations::attachments::AttachmentsEnumerator`]: the attachments of a
/// `get_many`, their details known up front and their contents read one at a time, as an
/// [`Iterator`]. It ends after the last attachment, or after the first error.
pub struct AttachmentsEnumerator {
    inner: AsyncAttachmentsEnumerator,
    runtime: Runtime,
}

impl AttachmentsEnumerator {
    pub(crate) fn new(inner: AsyncAttachmentsEnumerator, runtime: Runtime) -> Self {
        Self { inner, runtime }
    }

    /// Same as [`attachments`](AsyncAttachmentsEnumerator::attachments) in the async API: the
    /// details of every attachment found, in the order the contents arrive.
    pub fn attachments(&self) -> &[AttachmentDetails] {
        self.inner.attachments()
    }
}

impl Iterator for AttachmentsEnumerator {
    type Item = Result<AttachmentEnumeratorResult>;

    /// Reads the next attachment's content (the async API's
    /// [`next`](AsyncAttachmentsEnumerator::next)).
    fn next(&mut self) -> Option<Self::Item> {
        self.runtime.block_on(self.inner.next()).transpose()
    }
}

impl fmt::Debug for AttachmentsEnumerator {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AttachmentsEnumerator")
            .field("attachments", &self.inner.attachments())
            .finish_non_exhaustive()
    }
}
