//! Port of `Raven.Client/Documents/Commands/DeleteDocumentCommand.cs`.

use crate::exceptions::{Error, Result};
use crate::http::{RavenCommand, RavenRequest, ResponseType, ServerNode};
use crate::util::url_encode;

/// `DELETE /databases/{db}/docs?id=…`. Deleting a document that doesn't exist succeeds.
#[derive(Debug, Clone)]
pub struct DeleteDocumentCommand {
    id: String,
    change_vector: Option<String>,
}

impl DeleteDocumentCommand {
    /// Port of `DeleteDocumentCommand(id, changeVector)`. With a change vector the delete
    /// fails with [`Error::Concurrency`] unless the stored document has that change vector.
    pub fn new(id: impl Into<String>, change_vector: Option<&str>) -> Self {
        Self {
            id: id.into(),
            change_vector: change_vector.map(str::to_owned),
        }
    }
}

impl RavenCommand for DeleteDocumentCommand {
    type Result = ();

    fn is_read_request(&self) -> bool {
        false
    }

    fn response_type(&self) -> ResponseType {
        ResponseType::Empty
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        if self.id.is_empty() {
            return Err(Error::invalid_argument("_id cannot be null or empty"));
        }
        let mut request = RavenRequest::delete(format!(
            "{}/databases/{}/docs?id={}",
            node.url,
            node.database,
            url_encode(&self.id)
        ));
        request.add_change_vector_if_not_null(self.change_vector.as_deref())?;
        Ok(request)
    }

    fn into_result(self) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_the_request_like_csharp() {
        let node = ServerNode::new("http://127.0.0.1:8080", "db");
        let request = DeleteDocumentCommand::new("users/1", Some("A:2-x"))
            .create_request(&node)
            .unwrap();
        assert_eq!(request.method, http::Method::DELETE);
        assert_eq!(
            request.url,
            "http://127.0.0.1:8080/databases/db/docs?id=users%2F1"
        );
        assert_eq!(request.headers["If-Match"], "\"A:2-x\"");
        assert!(matches!(
            DeleteDocumentCommand::new("", None).create_request(&node),
            Err(Error::InvalidArgument { .. })
        ));
    }
}
