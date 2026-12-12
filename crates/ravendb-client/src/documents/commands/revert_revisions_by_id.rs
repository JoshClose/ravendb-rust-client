//! Port of `Raven.Client/Documents/Commands/RevertRevisionsByIdCommand.cs`.

use crate::exceptions::Result;
use crate::http::{RavenCommand, RavenRequest, RequestBody, ResponseType, ServerNode};
use serde::Serialize;
use std::collections::BTreeMap;

/// `POST /databases/{db}/revisions/revert/docs`: reverts each document to the revision with
/// the given change vector. Internal in C#; usually sent through
/// [`RevertRevisionsByIdOperation`](crate::documents::operations::revisions::RevertRevisionsByIdOperation),
/// which validates its arguments.
///
/// C# always compresses this body (it writes it with `DocumentConventions.Default`); here it
/// is compressed like every other body, as the store's conventions say.
#[derive(Debug, Clone)]
pub struct RevertRevisionsByIdCommand {
    id_to_change_vector: BTreeMap<String, String>,
}

/// Port of `RevertDocumentsToRevisionsRequest`.
#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct RevertDocumentsToRevisionsRequest<'a> {
    id_to_change_vector: &'a BTreeMap<String, String>,
}

impl RevertRevisionsByIdCommand {
    /// Port of `RevertRevisionsByIdCommand(idToChangeVector)`: document id to the change vector
    /// of the revision to revert it to.
    pub fn new(id_to_change_vector: BTreeMap<String, String>) -> Self {
        Self {
            id_to_change_vector,
        }
    }

    /// The documents to revert and their target revisions.
    pub fn id_to_change_vector(&self) -> &BTreeMap<String, String> {
        &self.id_to_change_vector
    }
}

impl RavenCommand for RevertRevisionsByIdCommand {
    type Result = ();

    fn is_read_request(&self) -> bool {
        false
    }

    fn response_type(&self) -> ResponseType {
        ResponseType::Empty
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        let body = RequestBody::json(&RevertDocumentsToRevisionsRequest {
            id_to_change_vector: &self.id_to_change_vector,
        })?;
        Ok(RavenRequest::post(format!(
            "{}/databases/{}/revisions/revert/docs",
            node.url, node.database
        ))
        .with_body(body))
    }

    fn into_result(self) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exposes_its_map() {
        let map = BTreeMap::from([("users/1".to_owned(), "A:1".to_owned())]);
        let command = RevertRevisionsByIdCommand::new(map.clone());
        assert_eq!(command.id_to_change_vector(), &map);
    }
}
