//! Port of `Raven.Client/Documents/Commands/DeleteRevisionsCommand.cs`.

use crate::documents::operations::revisions::DeleteRevisionsResult;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, RequestBody, ServerNode};

/// `DELETE /databases/{db}/admin/revisions`: deletes revisions of documents. Internal in C#;
/// get one from
/// [`DeleteRevisionsOperation`](crate::documents::operations::revisions::DeleteRevisionsOperation),
/// which validates the request and writes its body.
#[derive(Debug, Clone)]
pub struct DeleteRevisionsCommand {
    body: RequestBody,
    result: Option<DeleteRevisionsResult>,
}

impl DeleteRevisionsCommand {
    /// A command sending `body`, the serialized `DeleteRevisionsOperation.Parameters`.
    pub(crate) fn new(body: RequestBody) -> Self {
        Self { body, result: None }
    }
}

impl RavenCommand for DeleteRevisionsCommand {
    type Result = DeleteRevisionsResult;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::delete(format!(
            "{}/databases/{}/admin/revisions",
            node.url, node.database
        ))
        .with_body(self.body.clone()))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        let Some(response) = response else {
            return Err(Error::invalid_response());
        };
        self.result = Some(
            serde_json::from_slice(response)
                .map_err(|e| Error::deserialization("the delete revisions result", e))?,
        );
        Ok(())
    }

    fn into_result(self) -> DeleteRevisionsResult {
        take_result(self.result, "DeleteRevisionsCommand")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_number_of_deleted_revisions() {
        let mut command = DeleteRevisionsCommand::new(RequestBody::json("{}").unwrap());
        command
            .set_response(Some(br#"{"TotalDeletes":5}"#), false)
            .unwrap();
        assert_eq!(command.into_result().total_deletes, 5);
        let mut command = DeleteRevisionsCommand::new(RequestBody::json("{}").unwrap());
        assert!(command.set_response(None, false).is_err());
    }
}
