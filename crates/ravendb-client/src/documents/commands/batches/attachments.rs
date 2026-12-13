//! Port of `Raven.Client/Documents/Commands/Batches/PutAttachmentCommandData.cs`,
//! `DeleteAttachmentCommandData.cs`, `CopyAttachmentCommandData.cs` and
//! `MoveAttachmentCommandData.cs`.

use super::command_data::{CommandData, CommandType, require_not_blank, to_raw};
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::attachments::{AttachmentContent, stream_was_already_used};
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
#[derive(Debug, Clone)]
pub struct PutAttachmentCommandData {
    id: String,
    name: String,
    content: AttachmentContent,
    content_type: Option<String>,
    change_vector: Option<String>,
    from_etl: bool,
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
        // Port of PutAttachmentCommandHelper.ValidateStream: C# refuses a stream that isn't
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
        })
    }

    /// Port of `ContentType`.
    pub fn content_type(&self) -> Option<&str> {
        self.content_type.as_deref()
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
        })
    }

    fn attachment_content(&self) -> Option<&AttachmentContent> {
        Some(&self.content)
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
            r#"{"Id":"users/1","Name":"photo.png","ContentType":"image/png","ChangeVector":null,"Type":"AttachmentPUT","FromEtl":false}"#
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
