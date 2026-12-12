//! Port of `Raven.Client/Documents/Operations/Attachments/StoreAttachmentParameters.cs` and
//! `IStoreAttachmentParameters.cs` (7.2).

use super::{AttachmentContent, RemoteAttachmentParameters};
use crate::exceptions::{Error, Result};

/// Port of `StoreAttachmentParameters` (and the `IStoreAttachmentParameters` it implements):
/// an attachment to store, with its options. Pass it to
/// [`PutAttachmentOperation::from_parameters`](super::PutAttachmentOperation::from_parameters).
///
/// ```
/// use ravendb_client::documents::operations::attachments::{
///     PutAttachmentOperation, StoreAttachmentParameters,
/// };
///
/// let parameters = StoreAttachmentParameters::new("cv.pdf", b"%PDF")?
///     .content_type("application/pdf");
/// let put = PutAttachmentOperation::from_parameters("employees/1", parameters);
/// # Ok::<(), ravendb_client::Error>(())
/// ```
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct StoreAttachmentParameters {
    /// Port of `Name`.
    pub name: String,
    /// Port of `Stream`: the content.
    pub content: AttachmentContent,
    /// Port of `ChangeVector`: store only if the attachment's current change vector matches.
    pub change_vector: Option<String>,
    /// Port of `ContentType`.
    pub content_type: Option<String>,
    /// Port of `RemoteParameters`: upload the content to remote storage.
    pub remote_parameters: Option<RemoteAttachmentParameters>,
}

impl StoreAttachmentParameters {
    /// Port of `StoreAttachmentParameters(name, stream)`. Fails with
    /// [`Error::InvalidArgument`] when the name is empty or whitespace.
    pub fn new(name: impl Into<String>, content: impl Into<AttachmentContent>) -> Result<Self> {
        let name = name.into();
        if name.trim().is_empty() {
            return Err(Error::invalid_argument(
                "Attachment name cannot be null or whitespace. (Parameter 'name')",
            ));
        }
        Ok(Self {
            name,
            content: content.into(),
            change_vector: None,
            content_type: None,
            remote_parameters: None,
        })
    }

    /// Sets [`change_vector`](Self::change_vector).
    #[must_use]
    pub fn change_vector(mut self, change_vector: impl Into<String>) -> Self {
        self.change_vector = Some(change_vector.into());
        self
    }

    /// Sets [`content_type`](Self::content_type).
    #[must_use]
    pub fn content_type(mut self, content_type: impl Into<String>) -> Self {
        self.content_type = Some(content_type.into());
        self
    }

    /// Sets [`remote_parameters`](Self::remote_parameters).
    #[must_use]
    pub fn remote_parameters(mut self, parameters: RemoteAttachmentParameters) -> Self {
        self.remote_parameters = Some(parameters);
        self
    }
}
