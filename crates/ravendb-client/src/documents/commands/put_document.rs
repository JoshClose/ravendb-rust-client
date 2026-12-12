//! Port of `Raven.Client/Documents/Commands/PutDocumentCommand.cs`.

use crate::documents::commands::batches::PutResult;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, RequestBody, ServerNode};
use crate::util::url_encode;
use bytes::Bytes;
use serde::Serialize;

/// `PUT /databases/{db}/docs?id=…`: stores a document as is (raw JSON, including any
/// `@metadata`).
#[derive(Debug, Clone)]
pub struct PutDocumentCommand {
    id: String,
    change_vector: Option<String>,
    document: Bytes,
    result: Option<PutResult>,
}

impl PutDocumentCommand {
    /// Port of `PutDocumentCommand(conventions, id, changeVector, document)`. With a change
    /// vector the put fails with [`Error::Concurrency`] unless the stored document has that
    /// change vector. The conventions only matter to C# for compressing the body, which the
    /// request executor does here.
    pub fn new<T: Serialize + ?Sized>(
        id: impl Into<String>,
        change_vector: Option<&str>,
        document: &T,
    ) -> Result<Self> {
        let document =
            serde_json::to_vec(document).map_err(|e| Error::serialization("the document", e))?;
        Ok(Self {
            id: id.into(),
            change_vector: change_vector.map(str::to_owned),
            document: Bytes::from(document),
            result: None,
        })
    }
}

impl RavenCommand for PutDocumentCommand {
    type Result = PutResult;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        let mut request = RavenRequest::put(format!(
            "{}/databases/{}/docs?id={}",
            node.url,
            node.database,
            url_encode(&self.id)
        ))
        .with_body(RequestBody::Json(self.document.clone()));
        request.add_change_vector_if_not_null(self.change_vector.as_deref())?;
        Ok(request)
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        let Some(response) = response else {
            return Err(Error::invalid_response());
        };
        self.result = Some(
            serde_json::from_slice(response)
                .map_err(|e| Error::deserialization("the put result", e))?,
        );
        Ok(())
    }

    fn into_result(self) -> PutResult {
        take_result(self.result, "PutDocumentCommand")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    // Request shape as in the Node.js client's PutDocumentCommand tests
    // (test/Documents/Commands/PutDocumentCommandTests.ts).
    #[test]
    fn builds_the_request_like_csharp() {
        let node = ServerNode::new("http://127.0.0.1:8080", "db");
        let command =
            PutDocumentCommand::new("users/1 ü", Some("A:1-x"), &json!({"Name": "Marcin"}))
                .unwrap();
        let request = command.create_request(&node).unwrap();
        assert_eq!(request.method, http::Method::PUT);
        assert_eq!(
            request.url,
            "http://127.0.0.1:8080/databases/db/docs?id=users%2F1+%C3%BC"
        );
        assert_eq!(request.headers["If-Match"], "\"A:1-x\"");
        match request.body {
            Some(RequestBody::Json(body)) => assert_eq!(&body[..], br#"{"Name":"Marcin"}"#),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn reads_the_put_result() {
        let mut command = PutDocumentCommand::new("users/1", None, &json!({})).unwrap();
        assert!(matches!(
            command.set_response(None, false),
            Err(Error::InvalidData { .. })
        ));
        command
            .set_response(Some(br#"{"Id":"users/1","ChangeVector":"A:1-x"}"#), false)
            .unwrap();
        let result = command.into_result();
        assert_eq!(result.id, "users/1");
        assert_eq!(result.change_vector.as_deref(), Some("A:1-x"));
    }
}
