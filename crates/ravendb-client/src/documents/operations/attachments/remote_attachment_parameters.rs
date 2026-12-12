//! Port of `Raven.Client/Documents/Operations/Attachments/RemoteAttachmentParameters.cs`.

use crate::documents::attachments::RemoteAttachmentFlags;
use crate::exceptions::{Error, Result};
use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};

/// Port of `RemoteAttachmentParameters`: when and where the server uploads an attachment to
/// remote storage (Amazon S3 or Azure Blob Storage).
///
/// The attachment is stored in the database first; a background task on the server uploads it
/// to the destination named by [`identifier`](Self::identifier) at [`at`](Self::at).
///
/// ```
/// use chrono::{TimeZone, Utc};
/// use ravendb_client::documents::operations::attachments::RemoteAttachmentParameters;
///
/// let at = Utc.with_ymd_and_hms(2027, 1, 1, 0, 0, 0).unwrap();
/// let parameters = RemoteAttachmentParameters::new("archive-s3", at)?;
/// assert_eq!(parameters.identifier, "archive-s3");
/// # Ok::<(), ravendb_client::Error>(())
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct RemoteAttachmentParameters {
    /// Port of `At`: when (UTC) the server uploads the attachment.
    #[serde(with = "crate::serde::date_time")]
    pub at: DateTime<Utc>,
    /// Port of `Identifier`: the remote storage destination, as configured in the database's
    /// remote-attachments configuration.
    pub identifier: String,
    /// Port of the internal `Flags`, written to the server but set only by the server.
    #[serde(default)]
    pub(crate) flags: RemoteAttachmentFlags,
}

impl RemoteAttachmentParameters {
    /// Port of `RemoteAttachmentParameters(identifier, at)`. Fails for a blank identifier
    /// and for C#'s default date (`0001-01-01T00:00:00`).
    pub fn new(identifier: impl Into<String>, at: DateTime<Utc>) -> Result<Self> {
        let identifier = identifier.into();
        if identifier.trim().is_empty() {
            return Err(Error::invalid_argument(
                "Attachment identifier cannot be null or whitespace. (Parameter 'identifier')",
            ));
        }
        if at == csharp_default_date() {
            return Err(Error::invalid_argument(
                "Attachment upload date cannot be default value. (Parameter 'at')",
            ));
        }
        Ok(Self {
            at,
            identifier,
            flags: RemoteAttachmentFlags::None,
        })
    }

    /// Port of `RemoteAttachmentExtensions.IsRemoteStorageAttachment`: the content is already
    /// in remote storage, so a put sends none.
    pub(crate) fn is_remote_storage_attachment(&self) -> bool {
        self.flags == RemoteAttachmentFlags::Remote
    }
}

/// `default(DateTime)`.
fn csharp_default_date() -> DateTime<Utc> {
    NaiveDate::from_ymd_opt(1, 1, 1)
        .and_then(|date| date.and_hms_opt(0, 0, 0))
        .map(|naive| naive.and_utc())
        .unwrap_or(DateTime::<Utc>::MIN_UTC)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn writes_json_like_csharp() {
        let at = Utc.with_ymd_and_hms(2025, 1, 2, 3, 4, 5).unwrap()
            + chrono::Duration::nanoseconds(123_456_700);
        let parameters = RemoteAttachmentParameters::new("my-s3", at).unwrap();
        // C#'s RemoteAttachmentParameters.ToJson().
        let json = serde_json::to_string(&parameters).unwrap();
        assert_eq!(
            json,
            r#"{"At":"2025-01-02T03:04:05.1234567Z","Identifier":"my-s3","Flags":"None"}"#
        );
        assert_eq!(
            serde_json::from_str::<RemoteAttachmentParameters>(&json).unwrap(),
            parameters
        );
        let remote: RemoteAttachmentParameters = serde_json::from_str(
            r#"{"At":"2025-01-02T03:04:05Z","Identifier":"x","Flags":"Remote","New":1}"#,
        )
        .unwrap();
        assert!(remote.is_remote_storage_attachment());
        assert_eq!(remote.flags, RemoteAttachmentFlags::Remote);
        assert!(!parameters.is_remote_storage_attachment());
    }

    #[test]
    fn rejects_what_csharp_rejects() {
        let at = Utc.with_ymd_and_hms(2025, 1, 2, 3, 4, 5).unwrap();
        assert!(matches!(
            RemoteAttachmentParameters::new(" ", at),
            Err(Error::InvalidArgument { message, .. })
                if message == "Attachment identifier cannot be null or whitespace. (Parameter 'identifier')"
        ));
        assert!(matches!(
            RemoteAttachmentParameters::new("x", csharp_default_date()),
            Err(Error::InvalidArgument { message, .. })
                if message == "Attachment upload date cannot be default value. (Parameter 'at')"
        ));
    }
}
