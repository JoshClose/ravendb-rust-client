//! Port of `Raven.Client/Documents/Commands/Batches/PutAttachmentCommandData.cs`,
//! `DeleteAttachmentCommandData.cs`, `CopyAttachmentCommandData.cs` and
//! `MoveAttachmentCommandData.cs`.

use super::command_data::{CommandData, CommandType, require_not_blank, to_raw};
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::attachments::{
    AttachmentContent, RemoteAttachmentParameters, stream_was_already_used,
};
use crate::exceptions::Result;
use serde::Serialize;
use serde_json::value::RawValue;

/// `AttachmentPUT`: stores an attachment. The batch is sent as a multipart request with the
/// content after the commands.
///
/// The content is an [`AttachmentContent`]: bytes, or a
/// [`StreamBody`](crate::http::StreamBody) that is read while the batch is sent and never
/// held in memory as a whole.
///
/// ```no_run
/// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// use ravendb_client::documents::commands::batches::{
///     CommandData, PutAttachmentCommandData, SingleNodeBatchCommand,
/// };
/// use ravendb_client::http::StreamBody;
///
/// let video = tokio::fs::File::open("intro.mp4").await.expect("the file");
/// let commands: Vec<Box<dyn CommandData>> = vec![
///     Box::new(PutAttachmentCommandData::new(
///         "users/1",
///         "intro.mp4",
///         StreamBody::from_reader(video),
///         Some("video/mp4"),
///         None,
///     )?),
///     Box::new(PutAttachmentCommandData::new("users/1", "notes.txt", "hello", None, None)?),
/// ];
/// let executor = store.request_executor(None)?;
/// let mut batch = SingleNodeBatchCommand::new(executor.conventions(), commands);
/// executor.execute(&mut batch, None).await?;
/// # Ok(()) }
/// ```
///
/// C# takes a seekable `Stream` and rewinds it before each attempt. A stream here is read
/// once, so each put needs its own stream, and a batch whose stream was already read can't be
/// sent again; see [`SingleNodeBatchCommand`](super::SingleNodeBatchCommand).
///
/// With [`with_remote_parameters`](Self::with_remote_parameters) the server uploads the
/// attachment to remote storage (Amazon S3 or Azure Blob Storage) later.
#[derive(Debug, Clone)]
pub struct PutAttachmentCommandData {
    id: String,
    name: String,
    content: AttachmentContent,
    content_type: Option<String>,
    change_vector: Option<String>,
    from_etl: bool,
    remote_parameters: Option<RemoteAttachmentParameters>,
}

impl PutAttachmentCommandData {
    /// Port of `PutAttachmentCommandData(documentId, name, stream, contentType, changeVector)`.
    /// `content` is bytes (`Vec<u8>`, [`Bytes`](bytes::Bytes), `&'static [u8]`, `String`) or
    /// a [`StreamBody`](crate::http::StreamBody).
    ///
    /// Fails with [`Error::InvalidArgument`](crate::Error::InvalidArgument) when the document
    /// ID or name is empty or whitespace, and with
    /// [`Error::InvalidOperation`](crate::Error::InvalidOperation) when the stream was
    /// already sent with another request.
    pub fn new(
        document_id: impl Into<String>,
        name: impl Into<String>,
        content: impl Into<AttachmentContent>,
        content_type: Option<&str>,
        change_vector: Option<&str>,
    ) -> Result<Self> {
        let id = document_id.into();
        let name = name.into();
        require_not_blank(&id, "documentId")?;
        require_not_blank(&name, "name")?;
        let content = content.into();
        // Port of PutAttachmentCommandHelper.TryValidateStream: C# refuses a stream that isn't
        // at its start; a stream that was sent can't be read again.
        if content.is_consumed() {
            return Err(stream_was_already_used());
        }
        Ok(Self {
            id,
            name,
            content,
            content_type: content_type.map(str::to_owned),
            change_vector: change_vector.map(str::to_owned),
            from_etl: false,
            remote_parameters: None,
        })
    }

    /// Port of `PutAttachmentCommandData(documentId, name, stream, contentType, changeVector,
    /// remoteAttachmentParameters)`: the server uploads the attachment to remote storage as
    /// the parameters say.
    pub fn with_remote_parameters(mut self, parameters: RemoteAttachmentParameters) -> Self {
        self.remote_parameters = Some(parameters);
        self
    }

    /// Port of `ContentType`.
    pub fn content_type(&self) -> Option<&str> {
        self.content_type.as_deref()
    }

    /// Port of `RemoteParameters`.
    pub fn remote_parameters(&self) -> Option<&RemoteAttachmentParameters> {
        self.remote_parameters.as_ref()
    }
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct PutJson<'a> {
    id: &'a str,
    name: &'a str,
    content_type: Option<&'a str>,
    change_vector: Option<&'a str>,
    #[serde(rename = "Type")]
    command_type: &'static str,
    from_etl: bool,
    remote_parameters: Option<&'a RemoteAttachmentParameters>,
    /// The internal `Hash`, which only the server's ETL sets; `SizeInBytes` (likewise) is
    /// written only when set, so it is left out.
    hash: Option<&'a str>,
}

impl CommandData for PutAttachmentCommandData {
    fn id(&self) -> Option<&str> {
        Some(&self.id)
    }

    fn name(&self) -> Option<&str> {
        Some(&self.name)
    }

    fn change_vector(&self) -> Option<&str> {
        self.change_vector.as_deref()
    }

    fn command_type(&self) -> CommandType {
        CommandType::AttachmentPut
    }

    fn to_json(&self, _conventions: &DocumentConventions) -> Result<Box<RawValue>> {
        to_raw(&PutJson {
            id: &self.id,
            name: &self.name,
            content_type: self.content_type.as_deref(),
            change_vector: self.change_vector.as_deref(),
            command_type: "AttachmentPUT",
            from_etl: self.from_etl,
            remote_parameters: self.remote_parameters.as_ref(),
            hash: None,
        })
    }

    /// `None` when the content is already in remote storage (C#'s
    /// `PutAttachmentCommandHelper.TryValidateStream` returning false): such a put sends no
    /// content, so its stream is neither checked nor read.
    fn attachment_content(&self) -> Option<&AttachmentContent> {
        match &self.remote_parameters {
            Some(parameters) if parameters.is_remote_storage_attachment() => None,
            _ => Some(&self.content),
        }
    }
}

/// `AttachmentDELETE`: deletes an attachment.
#[derive(Debug, Clone)]
pub struct DeleteAttachmentCommandData {
    id: String,
    name: String,
    change_vector: Option<String>,
}

impl DeleteAttachmentCommandData {
    /// Port of `DeleteAttachmentCommandData(documentId, name, changeVector)`.
    pub fn new(
        document_id: impl Into<String>,
        name: impl Into<String>,
        change_vector: Option<&str>,
    ) -> Result<Self> {
        let id = document_id.into();
        let name = name.into();
        require_not_blank(&id, "documentId")?;
        require_not_blank(&name, "name")?;
        Ok(Self {
            id,
            name,
            change_vector: change_vector.map(str::to_owned),
        })
    }
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct DeleteJson<'a> {
    id: &'a str,
    name: &'a str,
    change_vector: Option<&'a str>,
    #[serde(rename = "Type")]
    command_type: &'static str,
}

impl CommandData for DeleteAttachmentCommandData {
    fn id(&self) -> Option<&str> {
        Some(&self.id)
    }

    fn name(&self) -> Option<&str> {
        Some(&self.name)
    }

    fn change_vector(&self) -> Option<&str> {
        self.change_vector.as_deref()
    }

    fn command_type(&self) -> CommandType {
        CommandType::AttachmentDelete
    }

    fn to_json(&self, _conventions: &DocumentConventions) -> Result<Box<RawValue>> {
        to_raw(&DeleteJson {
            id: &self.id,
            name: &self.name,
            change_vector: self.change_vector.as_deref(),
            command_type: "AttachmentDELETE",
        })
    }
}

/// What copy and move share.
#[derive(Debug, Clone)]
struct Transfer {
    id: String,
    name: String,
    destination_id: String,
    destination_name: String,
    change_vector: Option<String>,
}

impl Transfer {
    fn new(
        names: [&str; 4],
        id: String,
        name: String,
        destination_id: String,
        destination_name: String,
        change_vector: Option<&str>,
    ) -> Result<Self> {
        require_not_blank(&id, names[0])?;
        require_not_blank(&name, names[1])?;
        require_not_blank(&destination_id, names[2])?;
        require_not_blank(&destination_name, names[3])?;
        Ok(Self {
            id,
            name,
            destination_id,
            destination_name,
            change_vector: change_vector.map(str::to_owned),
        })
    }

    fn to_json(&self, command_type: &'static str) -> Result<Box<RawValue>> {
        #[derive(Serialize)]
        #[serde(rename_all = "PascalCase")]
        struct Json<'a> {
            id: &'a str,
            name: &'a str,
            destination_id: &'a str,
            destination_name: &'a str,
            change_vector: Option<&'a str>,
            #[serde(rename = "Type")]
            command_type: &'static str,
        }
        to_raw(&Json {
            id: &self.id,
            name: &self.name,
            destination_id: &self.destination_id,
            destination_name: &self.destination_name,
            change_vector: self.change_vector.as_deref(),
            command_type,
        })
    }
}

/// `AttachmentCOPY`: copies an attachment to another document (or name).
#[derive(Debug, Clone)]
pub struct CopyAttachmentCommandData(Transfer);

impl CopyAttachmentCommandData {
    /// Port of `CopyAttachmentCommandData(sourceDocumentId, sourceName,
    /// destinationDocumentId, destinationName, changeVector)`.
    pub fn new(
        source_document_id: impl Into<String>,
        source_name: impl Into<String>,
        destination_document_id: impl Into<String>,
        destination_name: impl Into<String>,
        change_vector: Option<&str>,
    ) -> Result<Self> {
        Transfer::new(
            [
                "sourceDocumentId",
                "sourceName",
                "destinationDocumentId",
                "destinationName",
            ],
            source_document_id.into(),
            source_name.into(),
            destination_document_id.into(),
            destination_name.into(),
            change_vector,
        )
        .map(Self)
    }

    /// Port of `DestinationId`.
    pub fn destination_id(&self) -> &str {
        &self.0.destination_id
    }

    /// Port of `DestinationName`.
    pub fn destination_name(&self) -> &str {
        &self.0.destination_name
    }
}

impl CommandData for CopyAttachmentCommandData {
    fn id(&self) -> Option<&str> {
        Some(&self.0.id)
    }

    fn name(&self) -> Option<&str> {
        Some(&self.0.name)
    }

    fn change_vector(&self) -> Option<&str> {
        self.0.change_vector.as_deref()
    }

    fn command_type(&self) -> CommandType {
        CommandType::AttachmentCopy
    }

    fn to_json(&self, _conventions: &DocumentConventions) -> Result<Box<RawValue>> {
        self.0.to_json("AttachmentCOPY")
    }
}

/// `AttachmentMOVE`: moves (renames) an attachment, possibly to another document.
#[derive(Debug, Clone)]
pub struct MoveAttachmentCommandData(Transfer);

impl MoveAttachmentCommandData {
    /// Port of `MoveAttachmentCommandData(documentId, name, destinationDocumentId,
    /// destinationName, changeVector)`.
    pub fn new(
        document_id: impl Into<String>,
        name: impl Into<String>,
        destination_document_id: impl Into<String>,
        destination_name: impl Into<String>,
        change_vector: Option<&str>,
    ) -> Result<Self> {
        Transfer::new(
            [
                "documentId",
                "name",
                "destinationDocumentId",
                "destinationName",
            ],
            document_id.into(),
            name.into(),
            destination_document_id.into(),
            destination_name.into(),
            change_vector,
        )
        .map(Self)
    }

    /// Port of `DestinationId`.
    pub fn destination_id(&self) -> &str {
        &self.0.destination_id
    }

    /// Port of `DestinationName`.
    pub fn destination_name(&self) -> &str {
        &self.0.destination_name
    }
}

impl CommandData for MoveAttachmentCommandData {
    fn id(&self) -> Option<&str> {
        Some(&self.0.id)
    }

    fn name(&self) -> Option<&str> {
        Some(&self.0.name)
    }

    fn change_vector(&self) -> Option<&str> {
        self.0.change_vector.as_deref()
    }

    fn command_type(&self) -> CommandType {
        CommandType::AttachmentMove
    }

    fn to_json(&self, _conventions: &DocumentConventions) -> Result<Box<RawValue>> {
        self.0.to_json("AttachmentMOVE")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Error;
    use crate::http::StreamBody;
    use bytes::Bytes;

    #[test]
    fn content_is_bytes_or_a_stream_that_was_not_sent() {
        let put = PutAttachmentCommandData::new("users/1", "a", vec![1, 2, 3], None, None).unwrap();
        assert!(matches!(
            put.attachment_content(),
            Some(AttachmentContent::Bytes(bytes)) if bytes[..] == [1, 2, 3]
        ));

        let body = StreamBody::from_reader(&b"abc"[..]);
        let put = PutAttachmentCommandData::new("users/1", "a", body.clone(), None, None).unwrap();
        assert!(matches!(
            put.attachment_content(),
            Some(AttachmentContent::Stream(stream)) if stream.shares_stream_with(&body)
        ));

        // What sending the stream does.
        assert!(body.take().is_some());
        let error = PutAttachmentCommandData::new("users/2", "a", body, None, None).unwrap_err();
        assert!(matches!(error, Error::InvalidOperation { .. }));
        assert!(error.to_string().starts_with(
            "It is forbidden to re-use the same stream for more than one attachment."
        ));
    }

    #[test]
    fn writes_json_like_csharp() {
        let conventions = DocumentConventions::default();
        let json = |data: &dyn CommandData| data.to_json(&conventions).unwrap().get().to_owned();
        assert_eq!(
            json(
                &PutAttachmentCommandData::new(
                    "users/1",
                    "photo.png",
                    vec![1, 2, 3],
                    Some("image/png"),
                    None
                )
                .unwrap()
            ),
            r#"{"Id":"users/1","Name":"photo.png","ContentType":"image/png","ChangeVector":null,"Type":"AttachmentPUT","FromEtl":false,"RemoteParameters":null,"Hash":null}"#
        );
        assert_eq!(
            json(&DeleteAttachmentCommandData::new("users/1", "photo.png", Some("A:1-x")).unwrap()),
            r#"{"Id":"users/1","Name":"photo.png","ChangeVector":"A:1-x","Type":"AttachmentDELETE"}"#
        );
        assert_eq!(
            json(
                &CopyAttachmentCommandData::new(
                    "users/1",
                    "photo.png",
                    "users/2",
                    "copy.png",
                    Some("A:1-x")
                )
                .unwrap()
            ),
            r#"{"Id":"users/1","Name":"photo.png","DestinationId":"users/2","DestinationName":"copy.png","ChangeVector":"A:1-x","Type":"AttachmentCOPY"}"#
        );
        assert_eq!(
            json(
                &MoveAttachmentCommandData::new(
                    "users/1",
                    "photo.png",
                    "users/2",
                    "moved.png",
                    None
                )
                .unwrap()
            ),
            r#"{"Id":"users/1","Name":"photo.png","DestinationId":"users/2","DestinationName":"moved.png","ChangeVector":null,"Type":"AttachmentMOVE"}"#
        );
    }

    #[test]
    fn remote_parameters_are_written_and_remote_content_is_not_sent() {
        use crate::documents::attachments::RemoteAttachmentFlags;
        use chrono::{TimeZone, Utc};

        let at = Utc.with_ymd_and_hms(2025, 1, 2, 3, 4, 5).unwrap();
        let parameters = RemoteAttachmentParameters::new("my-s3", at).unwrap();
        let put = PutAttachmentCommandData::new("users/1", "a.png", vec![1], None, Some("A:1-x"))
            .unwrap()
            .with_remote_parameters(parameters.clone());
        assert_eq!(
            put.to_json(&DocumentConventions::default()).unwrap().get(),
            r#"{"Id":"users/1","Name":"a.png","ContentType":null,"ChangeVector":"A:1-x","Type":"AttachmentPUT","FromEtl":false,"RemoteParameters":{"At":"2025-01-02T03:04:05.0000000Z","Identifier":"my-s3","Flags":"None"},"Hash":null}"#
        );
        assert_eq!(put.remote_parameters(), Some(&parameters));
        assert!(matches!(
            put.attachment_content(),
            Some(AttachmentContent::Bytes(bytes)) if bytes[..] == [1]
        ));

        let mut remote = parameters;
        remote.flags = RemoteAttachmentFlags::Remote;
        let put = put.with_remote_parameters(remote.clone());
        assert!(put.attachment_content().is_none());
        // Nor is a stream: the batch never looks at it.
        let body = StreamBody::from_reader(&b"abc"[..]);
        let put = PutAttachmentCommandData::new("users/1", "a.png", body.clone(), None, None)
            .unwrap()
            .with_remote_parameters(remote);
        assert!(put.attachment_content().is_none());
        assert!(!body.is_consumed());
    }

    #[test]
    fn blank_names_are_rejected() {
        assert!(matches!(
            DeleteAttachmentCommandData::new("users/1", " ", None),
            Err(Error::InvalidArgument { .. })
        ));
        assert!(matches!(
            MoveAttachmentCommandData::new("users/1", "a", "", "b", None),
            Err(Error::InvalidArgument { .. })
        ));
        assert!(PutAttachmentCommandData::new("", "a", Bytes::new(), None, None).is_err());
    }
}
