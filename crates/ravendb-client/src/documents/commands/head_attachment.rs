//! Port of `Raven.Client/Documents/Commands/HeadAttachmentCommand.cs`.

use crate::constants;
use crate::exceptions::{Error, Result};
use crate::http::{
    HttpCache, RavenCommand, RavenRequest, RavenResponse, ResponseDisposeHandling, ServerNode,
};
use crate::util::escape_data_string;
use http::StatusCode;

/// `HEAD /databases/{db}/attachments?id=…&name=…`: checks whether an attachment exists and
/// returns its change vector without reading it. The result is `None` when the attachment
/// (or its document) doesn't exist.
///
/// As in C#, a change vector passed to [`new`](Self::new) is sent as `If-None-Match`. The
/// request executor handles the server's `304 Not Modified` before the command sees it, so
/// the result is `None` in that case too.
///
/// ```no_run
/// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// use ravendb_client::RavenCommand;
/// use ravendb_client::documents::commands::HeadAttachmentCommand;
///
/// let mut command = HeadAttachmentCommand::new("users/1", "photo.png", None)?;
/// store.request_executor(None)?.execute(&mut command, None).await?;
/// if let Some(change_vector) = command.into_result() {
///     println!("photo.png exists: {change_vector}");
/// }
/// # Ok(()) }
/// ```
#[derive(Debug, Clone)]
pub struct HeadAttachmentCommand {
    document_id: String,
    name: String,
    change_vector: Option<String>,
    result: Option<String>,
}

impl HeadAttachmentCommand {
    /// Port of `HeadAttachmentCommand(documentId, name, changeVector)`. Fails with
    /// [`Error::InvalidArgument`] when the document ID or name is empty or whitespace.
    pub fn new(
        document_id: impl Into<String>,
        name: impl Into<String>,
        change_vector: Option<&str>,
    ) -> Result<Self> {
        let document_id = document_id.into();
        let name = name.into();
        for (value, parameter) in [(&document_id, "documentId"), (&name, "name")] {
            if value.trim().is_empty() {
                return Err(Error::invalid_argument(format!(
                    "Value cannot be null. (Parameter '{parameter}')"
                )));
            }
        }
        Ok(Self {
            document_id,
            name,
            change_vector: change_vector.map(str::to_owned),
            result: None,
        })
    }
}

impl RavenCommand for HeadAttachmentCommand {
    type Result = Option<String>;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        let mut request = RavenRequest::head(format!(
            "{}/databases/{}/attachments?id={}&name={}",
            node.url,
            node.database,
            escape_data_string(&self.document_id),
            escape_data_string(&self.name)
        ));
        if let Some(change_vector) = &self.change_vector {
            // C# adds it unquoted (TryAddWithoutValidation).
            request.add_header(constants::headers::IF_NONE_MATCH, change_vector)?;
        }
        Ok(request)
    }

    async fn process_response(
        &mut self,
        _cache: &HttpCache,
        response: RavenResponse,
        _url: &str,
    ) -> Result<ResponseDisposeHandling> {
        if response.status() == StatusCode::NOT_MODIFIED {
            self.result = self.change_vector.clone();
            return Ok(ResponseDisposeHandling::Automatic);
        }
        if response.status() == StatusCode::NOT_FOUND {
            self.result = None;
            return Ok(ResponseDisposeHandling::Automatic);
        }
        // Port of HttpExtensions.GetRequiredEtagHeader.
        let Some(change_vector) = response.etag_header() else {
            return Err(Error::invalid_operation(
                "Response didn't had an ETag header",
            ));
        };
        self.result = Some(change_vector);
        Ok(ResponseDisposeHandling::Automatic)
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        if response.is_some() {
            return Err(Error::invalid_response());
        }
        self.result = None;
        Ok(())
    }

    fn into_result(self) -> Option<String> {
        self.result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use http::HeaderMap;

    #[test]
    fn rejects_blank_ids_and_names() {
        let error = HeadAttachmentCommand::new(" ", "a", None).unwrap_err();
        assert_eq!(
            error.to_string(),
            "Value cannot be null. (Parameter 'documentId')"
        );
        let error = HeadAttachmentCommand::new("users/1", "", None).unwrap_err();
        assert!(matches!(error, Error::InvalidArgument { .. }));
    }

    #[tokio::test]
    async fn reads_the_change_vector_from_the_etag() {
        let cache = HttpCache::new(1024);
        let mut headers = HeaderMap::new();
        headers.insert("ETag", "\"A:3-abc\"".parse().unwrap());
        let mut command = HeadAttachmentCommand::new("users/1", "a.png", None).unwrap();
        command
            .process_response(
                &cache,
                RavenResponse::from_bytes("u", StatusCode::OK, headers, ""),
                "u",
            )
            .await
            .unwrap();
        assert_eq!(command.into_result().as_deref(), Some("A:3-abc"));

        let mut command = HeadAttachmentCommand::new("users/1", "a.png", None).unwrap();
        let error = command
            .process_response(
                &cache,
                RavenResponse::from_bytes("u", StatusCode::OK, HeaderMap::new(), ""),
                "u",
            )
            .await
            .unwrap_err();
        assert_eq!(error.to_string(), "Response didn't had an ETag header");

        let mut command = HeadAttachmentCommand::new("users/1", "a.png", Some("A:3-abc")).unwrap();
        command
            .process_response(
                &cache,
                RavenResponse::from_bytes("u", StatusCode::NOT_MODIFIED, HeaderMap::new(), ""),
                "u",
            )
            .await
            .unwrap();
        assert_eq!(command.into_result().as_deref(), Some("A:3-abc"));

        // What the request executor does for 404 and 304.
        let mut command = HeadAttachmentCommand::new("users/1", "a.png", Some("A:3-abc")).unwrap();
        command.set_response(None, true).unwrap();
        assert_eq!(command.into_result(), None);
        let mut command = HeadAttachmentCommand::new("users/1", "a.png", None).unwrap();
        assert!(command.set_response(Some(b"{}"), false).is_err());
    }
}
