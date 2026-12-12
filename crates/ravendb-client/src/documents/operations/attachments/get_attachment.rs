//! Port of `Raven.Client/Documents/Operations/Attachments/GetAttachmentOperation.cs`.

use super::attachment_details::require_not_blank;
use super::{AttachmentDetails, AttachmentResult, AttachmentStream, RemoteAttachmentParameters};
use crate::constants::headers;
use crate::documents::DocumentStore;
use crate::documents::attachments::AttachmentType;
use crate::documents::attachments::RemoteAttachmentFlags;
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::Operation;
use crate::exceptions::{Error, Result};
use crate::http::{
    HttpCache, RavenCommand, RavenRequest, RavenResponse, RequestBody, ResponseDisposeHandling,
    ResponseType, ServerNode,
};
use crate::util::{escape_data_string, unescape_data_string};
use http::StatusCode;
use serde::Serialize;

/// Reads an attachment of a document or of a revision. The result is `None` when there is no
/// such attachment.
///
/// The content is streamed: the [`AttachmentResult`] holds the HTTP response until its
/// stream is read to the end or dropped.
///
/// ```no_run
/// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// use ravendb_client::documents::operations::attachments::GetAttachmentOperation;
///
/// if let Some(attachment) = store
///     .operations()
///     .send(GetAttachmentOperation::new("users/1", "photo.png"))
///     .await?
/// {
///     let content = attachment.stream.bytes().await?;
///     assert_eq!(content.len() as i64, attachment.details.size);
/// }
/// # Ok(()) }
/// ```
#[derive(Debug, Clone)]
pub struct GetAttachmentOperation {
    document_id: String,
    name: String,
    attachment_type: AttachmentType,
    change_vector: Option<String>,
    from: Option<u64>,
    to: Option<u64>,
}

impl GetAttachmentOperation {
    /// Port of `GetAttachmentOperation(documentId, name, AttachmentType.Document, null)`: the
    /// attachment of the current document.
    pub fn new(document_id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            document_id: document_id.into(),
            name: name.into(),
            attachment_type: AttachmentType::Document,
            change_vector: None,
            from: None,
            to: None,
        }
    }

    /// Port of the `type` argument. [`AttachmentType::Revision`] reads the attachment as it
    /// was in the revision whose change vector is given with
    /// [`change_vector`](Self::change_vector), which is then required.
    #[must_use]
    pub fn attachment_type(mut self, attachment_type: AttachmentType) -> Self {
        self.attachment_type = attachment_type;
        self
    }

    /// Port of the `changeVector` argument: for a revision attachment, the change vector of
    /// the revision. C# ignores it for document attachments, and so does this port.
    #[must_use]
    pub fn change_vector(mut self, change_vector: impl Into<String>) -> Self {
        self.change_vector = Some(change_vector.into());
        self
    }

    /// Port of the `from` and `to` arguments: reads only part of the content, sent as an
    /// HTTP `Range` header (`bytes=from-to`, both inclusive). With only `to`, HTTP reads the
    /// header as a suffix: `range(None, Some(10))` asks for the last 10 bytes. A range the
    /// content doesn't cover fails with [`Error::InvalidAttachmentRange`].
    #[must_use]
    pub fn range(mut self, from: Option<u64>, to: Option<u64>) -> Self {
        self.from = from;
        self.to = to;
        self
    }
}

impl Operation for GetAttachmentOperation {
    type Command = GetAttachmentCommand;

    fn get_command(
        &self,
        _store: &DocumentStore,
        _conventions: &DocumentConventions,
        _cache: &HttpCache,
    ) -> Result<GetAttachmentCommand> {
        GetAttachmentCommand::new(
            self.document_id.clone(),
            self.name.clone(),
            self.attachment_type.clone(),
            self.change_vector.as_deref(),
            self.from,
            self.to,
        )
    }
}

/// `GET /databases/{db}/attachments?id=…&name=…`, or `POST` with the revision's change vector
/// for a revision attachment (C#'s internal `GetAttachmentOperation.GetAttachmentCommand`).
///
/// The result is `None` when the attachment doesn't exist.
#[derive(Debug)]
pub struct GetAttachmentCommand {
    document_id: String,
    name: String,
    attachment_type: AttachmentType,
    change_vector: Option<String>,
    from: Option<u64>,
    to: Option<u64>,
    result: Option<AttachmentResult>,
}

impl GetAttachmentCommand {
    /// Port of `GetAttachmentCommand(conventions, context, documentId, name, type,
    /// changeVector, from, to)`.
    ///
    /// Fails with [`Error::InvalidArgument`] when the document ID or name is empty or
    /// whitespace, when a non-document attachment has no change vector, or when `from` is
    /// greater than `to` (C#'s `RangeHeaderValue` check).
    pub fn new(
        document_id: impl Into<String>,
        name: impl Into<String>,
        attachment_type: AttachmentType,
        change_vector: Option<&str>,
        from: Option<u64>,
        to: Option<u64>,
    ) -> Result<Self> {
        let document_id = document_id.into();
        let name = name.into();
        require_not_blank(&document_id, "documentId")?;
        require_not_blank(&name, "name")?;
        if attachment_type != AttachmentType::Document && change_vector.is_none() {
            return Err(Error::invalid_argument(format!(
                "Change Vector cannot be null for attachment type {attachment_type} (Parameter 'changeVector')"
            )));
        }
        if let (Some(from), Some(to)) = (from, to)
            && from > to
        {
            return Err(Error::invalid_argument(format!(
                "from ('{from}') must be less than or equal to '{to}'. (Parameter 'from')"
            )));
        }
        Ok(Self {
            document_id,
            name,
            attachment_type,
            change_vector: change_vector.map(str::to_owned),
            from,
            to,
            result: None,
        })
    }
}

/// The body of a revision attachment request.
#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct RevisionBody<'a> {
    #[serde(rename = "Type")]
    attachment_type: &'a AttachmentType,
    change_vector: Option<&'a str>,
}

/// An optional number as C# interpolates a `long?`: empty when null.
fn bound(value: Option<u64>) -> String {
    value.map(|v| v.to_string()).unwrap_or_default()
}

impl GetAttachmentCommand {
    /// The `Attachment-RemoteParameters-*` headers 7.2 sends for an attachment with remote
    /// parameters (C# 7.2's `GetAttachmentCommand.ProcessResponse`).
    fn remote_parameters<'a>(
        &self,
        header: impl Fn(&str) -> Option<&'a str>,
    ) -> Result<Option<RemoteAttachmentParameters>> {
        let identifier = header(headers::ATTACHMENT_REMOTE_PARAMETERS_IDENTIFIER)
            .map(unescape_data_string)
            .filter(|identifier| !identifier.is_empty());
        let Some(identifier) = identifier else {
            return Ok(None);
        };
        let at_header = headers::ATTACHMENT_REMOTE_PARAMETERS_AT;
        let at = header(at_header).ok_or_else(|| self.missing_header(at_header))?;
        let at =
            crate::serde::parse_date_time(at.trim()).map_err(|_| self.bad_header(at_header, at))?;
        let flags_header = headers::ATTACHMENT_REMOTE_PARAMETERS_FLAGS;
        let flags = header(flags_header).ok_or_else(|| self.missing_header(flags_header))?;
        // Enum.TryParse: the name or the number.
        let flags = match flags.trim() {
            "None" | "0" => RemoteAttachmentFlags::None,
            "Remote" | "1" => RemoteAttachmentFlags::Remote,
            _ => return Err(self.bad_header(flags_header, flags)),
        };
        Ok(Some(RemoteAttachmentParameters {
            at,
            identifier,
            flags,
        }))
    }

    fn missing_header(&self, header: &str) -> Error {
        Error::invalid_operation(format!(
            "Attachment remote parameters header '{header}' is missing for attachment '{}' on document '{}'.",
            self.name, self.document_id
        ))
    }

    fn bad_header(&self, header: &str, value: &str) -> Error {
        Error::invalid_operation(format!(
            "Attachment remote parameters header '{header}' has invalid value '{value}' for attachment '{}' on document '{}'.",
            self.name, self.document_id
        ))
    }
}

impl RavenCommand for GetAttachmentCommand {
    type Result = Option<AttachmentResult>;

    fn is_read_request(&self) -> bool {
        true
    }

    fn response_type(&self) -> ResponseType {
        ResponseType::Empty
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        let url = format!(
            "{}/databases/{}/attachments?id={}&name={}",
            node.url,
            node.database,
            escape_data_string(&self.document_id),
            escape_data_string(&self.name)
        );
        let mut request = if self.attachment_type == AttachmentType::Document {
            RavenRequest::get(url)
        } else {
            RavenRequest::post(url).with_body(RequestBody::json(&RevisionBody {
                attachment_type: &self.attachment_type,
                change_vector: self.change_vector.as_deref(),
            })?)
        };
        if self.from.is_some() || self.to.is_some() {
            // .NET's RangeHeaderValue(from, to).
            request.add_header(
                "Range",
                &format!("bytes={}-{}", bound(self.from), bound(self.to)),
            )?;
        }
        Ok(request)
    }

    async fn process_response(
        &mut self,
        _cache: &HttpCache,
        response: RavenResponse,
        _url: &str,
    ) -> Result<ResponseDisposeHandling> {
        let size = response
            .header("Attachment-Size")
            .and_then(|size| size.trim().parse().ok())
            .unwrap_or(0);
        let details = AttachmentDetails {
            name: self.name.clone(),
            hash: response
                .header("Attachment-Hash")
                .unwrap_or_default()
                .to_owned(),
            content_type: response.header("Content-Type").map(str::to_owned),
            size,
            change_vector: response.etag_header().unwrap_or_default(),
            document_id: self.document_id.clone(),
            remote_parameters: self.remote_parameters(|name| response.header(name))?,
        };
        self.result = Some(AttachmentResult {
            details,
            stream: AttachmentStream::new(response.into_stream()),
        });
        Ok(ResponseDisposeHandling::Manually)
    }

    fn on_response_failure(&mut self, response_status: StatusCode) -> Result<()> {
        // Port of InvalidAttachmentRangeException.ThrowFor (its wording included).
        if response_status == StatusCode::RANGE_NOT_SATISFIABLE {
            return Err(Error::InvalidAttachmentRange {
                message: format!(
                    "There requested range '{}-{}' is invalid for '{}' in document '{}'.",
                    bound(self.from),
                    bound(self.to),
                    self.name,
                    self.document_id
                ),
            });
        }
        Ok(())
    }

    fn into_result(self) -> Option<AttachmentResult> {
        self.result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use http::HeaderMap;

    fn command() -> GetAttachmentCommand {
        GetAttachmentCommand::new(
            "users/1",
            "a.png",
            AttachmentType::Document,
            None,
            None,
            None,
        )
        .unwrap()
    }

    #[test]
    fn validates_like_csharp() {
        let error = GetAttachmentCommand::new(
            "users/1",
            "a.png",
            AttachmentType::Revision,
            None,
            None,
            None,
        )
        .unwrap_err();
        assert_eq!(
            error.to_string(),
            "Change Vector cannot be null for attachment type Revision (Parameter 'changeVector')"
        );
        let error = GetAttachmentCommand::new(
            "users/1",
            "a.png",
            AttachmentType::Document,
            None,
            Some(10),
            Some(5),
        )
        .unwrap_err();
        assert_eq!(
            error.to_string(),
            "from ('10') must be less than or equal to '5'. (Parameter 'from')"
        );
        let error = GetAttachmentCommand::new("", "a", AttachmentType::Document, None, None, None)
            .unwrap_err();
        assert!(matches!(error, Error::InvalidArgument { .. }));
    }

    #[tokio::test]
    async fn reads_the_details_from_the_headers_and_streams_the_content() {
        let mut headers = HeaderMap::new();
        headers.insert("Content-Type", "image/png".parse().unwrap());
        headers.insert("ETag", "\"A:2-x\"".parse().unwrap());
        headers.insert(
            "Attachment-Hash",
            "EcDnm3HDl2zNDALRMQ4lFsCO3J2Lb1fM1oDWOk2Octo="
                .parse()
                .unwrap(),
        );
        headers.insert("Attachment-Size", "3".parse().unwrap());
        let mut command = command();
        let handling = command
            .process_response(
                &HttpCache::new(1024),
                RavenResponse::from_bytes("u", StatusCode::OK, headers, &b"\x01\x02\x03"[..]),
                "u",
            )
            .await
            .unwrap();
        assert!(matches!(handling, ResponseDisposeHandling::Manually));
        let result = command.into_result().unwrap();
        assert_eq!(result.details.name, "a.png");
        assert_eq!(result.details.document_id, "users/1");
        assert_eq!(result.details.content_type.as_deref(), Some("image/png"));
        assert_eq!(result.details.change_vector, "A:2-x");
        assert_eq!(
            result.details.hash,
            "EcDnm3HDl2zNDALRMQ4lFsCO3J2Lb1fM1oDWOk2Octo="
        );
        assert_eq!(result.details.size, 3);
        assert_eq!(&result.stream.bytes().await.unwrap()[..], [1, 2, 3]);
    }

    async fn remote_parameters_of(
        pairs: &[(&'static str, &'static str)],
    ) -> Result<Option<RemoteAttachmentParameters>> {
        let mut headers = HeaderMap::new();
        for (name, value) in pairs {
            headers.insert(*name, value.parse().unwrap());
        }
        let mut command = command();
        command
            .process_response(
                &HttpCache::new(1024),
                RavenResponse::from_bytes("u", StatusCode::OK, headers, ""),
                "u",
            )
            .await?;
        Ok(command.into_result().unwrap().details.remote_parameters)
    }

    // C# 7.2's GetAttachmentCommand reads the remote parameters from three headers and
    // fails when the identifier comes without the other two.
    #[tokio::test]
    async fn reads_remote_parameters_from_the_headers() {
        let remote = remote_parameters_of(&[
            ("Attachment-RemoteParameters-Identifier", "S3%20Test%261"),
            (
                "Attachment-RemoteParameters-At",
                "2026-01-02T03:04:05.1234567Z",
            ),
            ("Attachment-RemoteParameters-Flags", "Remote"),
        ])
        .await
        .unwrap()
        .unwrap();
        assert_eq!(remote.identifier, "S3 Test&1");
        assert_eq!(
            crate::serde::format_date_time(&remote.at),
            "2026-01-02T03:04:05.1234567Z"
        );
        assert_eq!(remote.flags, RemoteAttachmentFlags::Remote);

        assert_eq!(remote_parameters_of(&[]).await.unwrap(), None);
        assert_eq!(
            remote_parameters_of(&[("Attachment-RemoteParameters-Identifier", "")])
                .await
                .unwrap(),
            None
        );

        let error = remote_parameters_of(&[("Attachment-RemoteParameters-Identifier", "S3")])
            .await
            .unwrap_err();
        assert_eq!(
            error.to_string(),
            "Attachment remote parameters header 'Attachment-RemoteParameters-At' is missing for attachment 'a.png' on document 'users/1'."
        );
        let error = remote_parameters_of(&[
            ("Attachment-RemoteParameters-Identifier", "S3"),
            ("Attachment-RemoteParameters-At", "yesterday"),
            ("Attachment-RemoteParameters-Flags", "None"),
        ])
        .await
        .unwrap_err();
        assert_eq!(
            error.to_string(),
            "Attachment remote parameters header 'Attachment-RemoteParameters-At' has invalid value 'yesterday' for attachment 'a.png' on document 'users/1'."
        );
        let error = remote_parameters_of(&[
            ("Attachment-RemoteParameters-Identifier", "S3"),
            ("Attachment-RemoteParameters-At", "2026-01-02T03:04:05Z"),
        ])
        .await
        .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("'Attachment-RemoteParameters-Flags' is missing")
        );
        let error = remote_parameters_of(&[
            ("Attachment-RemoteParameters-Identifier", "S3"),
            ("Attachment-RemoteParameters-At", "2026-01-02T03:04:05Z"),
            ("Attachment-RemoteParameters-Flags", "Elsewhere"),
        ])
        .await
        .unwrap_err();
        assert!(error.to_string().contains("has invalid value 'Elsewhere'"));
    }

    #[tokio::test]
    async fn missing_headers_leave_defaults() {
        let mut headers = HeaderMap::new();
        headers.insert("Attachment-Size", "not a number".parse().unwrap());
        let mut command = command();
        command
            .process_response(
                &HttpCache::new(1024),
                RavenResponse::from_bytes("u", StatusCode::OK, headers, ""),
                "u",
            )
            .await
            .unwrap();
        let result = command.into_result().unwrap();
        assert_eq!(result.details.size, 0);
        assert_eq!(result.details.content_type, None);
        assert_eq!(result.details.hash, "");
    }

    #[test]
    fn a_missing_attachment_is_none() {
        // The request executor doesn't call process_response for a 404 of an Empty command.
        assert!(command().into_result().is_none());
    }

    #[test]
    fn unsatisfiable_ranges_fail_with_invalid_attachment_range() {
        let mut command = GetAttachmentCommand::new(
            "users/1",
            "a.png",
            AttachmentType::Document,
            None,
            Some(100),
            None,
        )
        .unwrap();
        let error = command
            .on_response_failure(StatusCode::RANGE_NOT_SATISFIABLE)
            .unwrap_err();
        assert!(matches!(error, Error::InvalidAttachmentRange { .. }));
        assert_eq!(
            error.to_string(),
            "There requested range '100-' is invalid for 'a.png' in document 'users/1'."
        );
        command
            .on_response_failure(StatusCode::INTERNAL_SERVER_ERROR)
            .unwrap();
    }
}
