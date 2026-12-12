//! Port of `RevertRevisionsByIdOperation.cs` (`Raven.Client.Documents.Operations.Revisions`).

use crate::documents::DocumentStore;
use crate::documents::commands::RevertRevisionsByIdCommand;
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::Operation;
use crate::exceptions::{Error, Result};
use crate::http::HttpCache;
use std::collections::BTreeMap;

/// Port of `RevertRevisionsByIdOperation`: reverts documents to earlier revisions, each to the
/// revision with the given change vector. Reverting writes a new version of the document (and
/// so a new revision).
///
/// Send it with `store.operations().send(…)`. The arguments are checked as C#'s constructors
/// check them, when the operation is sent.
#[derive(Debug, Clone)]
pub struct RevertRevisionsByIdOperation {
    request: Request,
}

#[derive(Debug, Clone)]
enum Request {
    Many(BTreeMap<String, String>),
    One { id: String, change_vector: String },
}

impl RevertRevisionsByIdOperation {
    /// Port of `RevertRevisionsByIdOperation(idToChangeVector)`: document id to the change
    /// vector of the revision to revert it to. It must not be empty.
    pub fn new<I, K, V>(id_to_change_vector: I) -> Self
    where
        I: IntoIterator<Item = (K, V)>,
        K: Into<String>,
        V: Into<String>,
    {
        Self {
            request: Request::Many(
                id_to_change_vector
                    .into_iter()
                    .map(|(id, change_vector)| (id.into(), change_vector.into()))
                    .collect(),
            ),
        }
    }

    /// Port of `RevertRevisionsByIdOperation(id, changeVector)`: one document. Neither may
    /// be empty.
    pub fn for_document(id: impl Into<String>, change_vector: impl Into<String>) -> Self {
        Self {
            request: Request::One {
                id: id.into(),
                change_vector: change_vector.into(),
            },
        }
    }

    /// The documents to revert, checked as C#'s constructors check them.
    fn id_to_change_vector(&self) -> Result<BTreeMap<String, String>> {
        match &self.request {
            Request::Many(map) => {
                if map.is_empty() {
                    return Err(Error::invalid_argument(
                        "idToChangeVector must contain at least one item.",
                    ));
                }
                Ok(map.clone())
            }
            Request::One { id, change_vector } => {
                if id.is_empty() {
                    return Err(Error::invalid_argument("id cannot be null or empty."));
                }
                if change_vector.is_empty() {
                    return Err(Error::invalid_argument("cv cannot be null or empty."));
                }
                Ok(BTreeMap::from([(id.clone(), change_vector.clone())]))
            }
        }
    }
}

impl Operation for RevertRevisionsByIdOperation {
    type Command = RevertRevisionsByIdCommand;

    fn get_command(
        &self,
        _store: &DocumentStore,
        _conventions: &DocumentConventions,
        _cache: &HttpCache,
    ) -> Result<RevertRevisionsByIdCommand> {
        Ok(RevertRevisionsByIdCommand::new(self.id_to_change_vector()?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(operation: &RevertRevisionsByIdOperation) -> String {
        match operation.id_to_change_vector() {
            Err(Error::InvalidArgument { message }) => message,
            other => panic!("expected an invalid argument, got {other:?}"),
        }
    }

    #[test]
    fn validates_like_csharp() {
        assert_eq!(
            message(&RevertRevisionsByIdOperation::new(
                Vec::<(String, String)>::new()
            )),
            "idToChangeVector must contain at least one item."
        );
        assert_eq!(
            message(&RevertRevisionsByIdOperation::for_document("", "A:1")),
            "id cannot be null or empty."
        );
        assert_eq!(
            message(&RevertRevisionsByIdOperation::for_document("users/1", "")),
            "cv cannot be null or empty."
        );
        assert_eq!(
            RevertRevisionsByIdOperation::for_document("users/1", "A:1")
                .id_to_change_vector()
                .unwrap()["users/1"],
            "A:1"
        );
    }
}
