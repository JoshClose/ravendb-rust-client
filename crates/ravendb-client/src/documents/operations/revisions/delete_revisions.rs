//! Port of `DeleteRevisionsOperation.cs` (with its `Parameters` and `Result`)
//! (`Raven.Client.Documents.Operations.Revisions`).

use crate::documents::commands::DeleteRevisionsCommand;
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::MaintenanceOperation;
use crate::exceptions::{Error, Result};
use crate::http::RequestBody;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Port of `DeleteRevisionsOperation`: deletes revisions of documents: all of them, those
/// created in a date range, or (for one document) those with given change vectors.
///
/// Send it with `store.maintenance().send(…)`. The arguments are checked as C#'s constructors
/// check them, when the operation is sent and before anything goes to the server:
///
/// - at least one id, none of them empty;
/// - with [`change_vectors`](Self::change_vectors): exactly one id, no date range and no
///   empty change vector;
/// - otherwise, when both ends of the [`range`](Self::range) are set, `from` before `to`.
#[derive(Debug, Clone)]
pub struct DeleteRevisionsOperation {
    parameters: DeleteRevisionsParameters,
}

/// Port of `DeleteRevisionsOperation.Parameters` (internal in C#), serialized as the request
/// body in C#'s property order.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "PascalCase")]
struct DeleteRevisionsParameters {
    document_ids: Vec<String>,
    remove_force_created_revisions: bool,
    revisions_change_vectors: Option<Vec<String>>,
    #[serde(with = "crate::serde::date_time::option")]
    from: Option<DateTime<Utc>>,
    #[serde(with = "crate::serde::date_time::option")]
    to: Option<DateTime<Utc>>,
}

/// Port of `DeleteRevisionsOperation.Result`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct DeleteRevisionsResult {
    /// Port of `TotalDeletes`: how many revisions were deleted.
    pub total_deletes: i64,
}

impl DeleteRevisionsOperation {
    /// Port of `DeleteRevisionsOperation(documentIds)`: every revision of these documents.
    pub fn new<I, S>(document_ids: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            parameters: DeleteRevisionsParameters {
                document_ids: document_ids.into_iter().map(Into::into).collect(),
                ..DeleteRevisionsParameters::default()
            },
        }
    }

    /// Port of `DeleteRevisionsOperation(documentId)`: every revision of one document.
    pub fn for_document(document_id: impl Into<String>) -> Self {
        Self::new([document_id.into()])
    }

    /// Port of the `from` and `to` arguments: only revisions created in this range (either end
    /// may be open).
    #[must_use]
    pub fn range(mut self, from: Option<DateTime<Utc>>, to: Option<DateTime<Utc>>) -> Self {
        self.parameters.from = from;
        self.parameters.to = to;
        self
    }

    /// Port of `DeleteRevisionsOperation(documentId, revisionsChangeVectors)`: only the
    /// revisions with these change vectors (the operation must name exactly one document).
    #[must_use]
    pub fn change_vectors<I, S>(mut self, change_vectors: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.parameters.revisions_change_vectors =
            Some(change_vectors.into_iter().map(Into::into).collect());
        self
    }

    /// Port of the `removeForceCreatedRevisions` argument: also delete revisions created by
    /// force (default `false`).
    #[must_use]
    pub fn remove_force_created_revisions(mut self, remove: bool) -> Self {
        self.parameters.remove_force_created_revisions = remove;
        self
    }
}

impl DeleteRevisionsParameters {
    /// Port of `Parameters.Validate`.
    fn validate(&self) -> Result<()> {
        if self.document_ids.is_empty() {
            return Err(Error::invalid_argument(
                "request 'DocumentIds' cannot be null or empty.",
            ));
        }
        if self.document_ids.iter().any(String::is_empty) {
            return Err(Error::invalid_argument(
                "request 'DocumentIds' contains null or empty ids.",
            ));
        }
        match self.revisions_change_vectors.as_deref() {
            None | Some([]) => {
                if let (Some(from), Some(to)) = (self.from, self.to)
                    && from >= to
                {
                    return Err(Error::invalid_argument("'To' must be greater than 'From'."));
                }
            }
            Some(change_vectors) => {
                if self.document_ids.len() > 1 {
                    return Err(Error::invalid_argument(
                        "The request must include exactly one document ID when deleting specific revisions by their change-vectors.",
                    ));
                }
                if self.from.is_some() {
                    return Err(Error::invalid_argument(
                        "request 'From' cannot have a value when deleting specific revisions by their change-vectors.",
                    ));
                }
                if self.to.is_some() {
                    return Err(Error::invalid_argument(
                        "request 'To' cannot have a value when deleting specific revisions by their change-vectors.",
                    ));
                }
                if change_vectors.iter().any(String::is_empty) {
                    return Err(Error::invalid_argument(
                        "request 'RevisionsChangeVectors' contains null or empty change-vectors.",
                    ));
                }
            }
        }
        Ok(())
    }
}

impl MaintenanceOperation for DeleteRevisionsOperation {
    type Command = DeleteRevisionsCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<DeleteRevisionsCommand> {
        self.parameters.validate()?;
        Ok(DeleteRevisionsCommand::new(RequestBody::json(
            &self.parameters,
        )?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::documents::operations::fixture_support::conventions;
    use chrono::TimeZone;

    fn error(operation: DeleteRevisionsOperation) -> String {
        match operation.get_command(&conventions()) {
            Err(Error::InvalidArgument { message }) => message,
            other => panic!("expected an invalid argument, got {other:?}"),
        }
    }

    #[test]
    fn validates_like_csharp() {
        let date = |d| Utc.with_ymd_and_hms(2024, 1, d, 0, 0, 0).unwrap();
        assert_eq!(
            error(DeleteRevisionsOperation::new(Vec::<String>::new())),
            "request 'DocumentIds' cannot be null or empty."
        );
        assert_eq!(
            error(DeleteRevisionsOperation::new(["a", ""])),
            "request 'DocumentIds' contains null or empty ids."
        );
        assert_eq!(
            error(DeleteRevisionsOperation::for_document("a").range(Some(date(2)), Some(date(2)))),
            "'To' must be greater than 'From'."
        );
        assert!(
            error(DeleteRevisionsOperation::new(["a", "b"]).change_vectors(["A:1"]))
                .starts_with("The request must include exactly one document ID")
        );
        assert!(
            error(
                DeleteRevisionsOperation::for_document("a")
                    .change_vectors(["A:1"])
                    .range(Some(date(1)), None)
            )
            .starts_with("request 'From' cannot have a value")
        );
        assert!(
            error(
                DeleteRevisionsOperation::for_document("a")
                    .change_vectors(["A:1"])
                    .range(None, Some(date(1)))
            )
            .starts_with("request 'To' cannot have a value")
        );
        assert_eq!(
            error(DeleteRevisionsOperation::for_document("a").change_vectors([""])),
            "request 'RevisionsChangeVectors' contains null or empty change-vectors."
        );
        // An empty change-vector list counts as none, so a range is allowed.
        assert!(
            DeleteRevisionsOperation::for_document("a")
                .change_vectors(Vec::<String>::new())
                .range(Some(date(1)), Some(date(2)))
                .get_command(&conventions())
                .is_ok()
        );
    }
}
