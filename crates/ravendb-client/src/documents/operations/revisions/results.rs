//! Port of `RevertResult.cs` (`OperationResult`, `EnforceConfigurationResult`,
//! `AdoptOrphanedRevisionsResult`, `RevertResult`) and `RevisionIncludeResult.cs`
//! (`Raven.Client.Documents.Operations.Revisions`).
//!
//! The results are read-only here: the merging, cloning and `ToJson` members serve the server
//! and are not ported. A completed operation reports its result as
//! [`OperationResult::Other`]; convert it with `TryFrom`.

use crate::documents::operations::OperationResult;
use crate::exceptions::{Error, Result};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::collections::BTreeMap;

/// Declares a result of a revisions operation: the fields of C#'s abstract
/// `Raven.Client.Documents.Operations.Revisions.OperationResult` plus its own.
macro_rules! revisions_operation_result {
    (
        $(#[$meta:meta])*
        $name:ident, $what:literal {
            $($(#[$field_meta:meta])* $field:ident: $ty:ty,)*
        }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
        #[serde(rename_all = "PascalCase", default)]
        #[non_exhaustive]
        pub struct $name {
            $($(#[$field_meta])* pub $field: $ty,)*
            /// Port of `ScannedRevisions`: how many revisions were scanned.
            pub scanned_revisions: i32,
            /// Port of `ScannedDocuments`: how many documents were scanned.
            pub scanned_documents: i32,
            /// Port of `Warnings`: warnings by document id (or by failure, for a collection).
            #[serde(deserialize_with = "crate::http::server_node::null_as_default")]
            pub warnings: BTreeMap<String, String>,
            /// Port of `Message`.
            pub message: Option<String>,
            /// Port of `LastProcessedEtags`: the last etag processed, by database. Pass it as
            /// `start_from_etags` to resume.
            #[serde(deserialize_with = "crate::http::server_node::null_as_default")]
            pub last_processed_etags: BTreeMap<String, i64>,
            /// Port of `EtagBarriersUsed`: the etag barrier of this run, by database. Pass it
            /// as `etag_barriers` to resume.
            #[serde(deserialize_with = "crate::http::server_node::null_as_default")]
            pub etag_barriers_used: BTreeMap<String, i64>,
            /// Port of `NodeTags`: the node that processed each database. Pass it as
            /// `node_tags` to resume.
            #[serde(deserialize_with = "crate::http::server_node::null_as_default")]
            pub node_tags: BTreeMap<String, String>,
        }

        impl TryFrom<OperationResult> for $name {
            type Error = Error;

            /// Reads the result of a completed operation.
            fn try_from(result: OperationResult) -> Result<Self> {
                from_operation_result(result, $what)
            }
        }

        impl TryFrom<&OperationResult> for $name {
            type Error = Error;

            /// Reads the result of a completed operation.
            fn try_from(result: &OperationResult) -> Result<Self> {
                from_operation_result(result.clone(), $what)
            }
        }
    };
}

fn from_operation_result<T: DeserializeOwned>(result: OperationResult, what: &str) -> Result<T> {
    match result {
        OperationResult::Other(value) => {
            serde_json::from_value(value).map_err(|e| Error::deserialization(what, e))
        }
        other => Err(Error::invalid_operation(format!(
            "expected {what}, but the operation returned {other:?}"
        ))),
    }
}

revisions_operation_result! {
    /// Port of `EnforceConfigurationResult`: what
    /// [`EnforceRevisionsConfigurationOperation`](super::EnforceRevisionsConfigurationOperation)
    /// did.
    EnforceConfigurationResult, "the enforce configuration result" {
        /// Port of `RemovedRevisions`: how many revisions were deleted.
        removed_revisions: i32,
    }
}

revisions_operation_result! {
    /// Port of `AdoptOrphanedRevisionsResult`: what
    /// [`AdoptOrphanedRevisionsOperation`](super::AdoptOrphanedRevisionsOperation) did.
    AdoptOrphanedRevisionsResult, "the adopt orphaned revisions result" {
        /// Port of `AdoptedCount`: how many documents' revisions were adopted.
        adopted_count: i32,
    }
}

revisions_operation_result! {
    /// Port of `RevertResult`: what a revert of documents to an earlier point in time did
    /// (`RevertRevisionsOperation`, a server-wide maintenance operation).
    RevertResult, "the revert result" {
        /// Port of `RevertedDocuments`: how many documents were reverted.
        reverted_documents: i32,
    }
}

/// Port of `RevisionIncludeResult` (internal in C#): a revision included in a query or load
/// result (`include revisions(…)`), as it appears under `RevisionIncludes`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct RevisionIncludeResult {
    /// Port of `Id`: the document id.
    pub id: Option<String>,
    /// Port of `ChangeVector`: the revision's change vector.
    pub change_vector: Option<String>,
    /// Port of `Before`: the date the revision was looked up by, if any.
    #[serde(with = "crate::serde::date_time::option")]
    pub before: Option<DateTime<Utc>>,
    /// Port of `Revision`: the revision, with its `@metadata`.
    pub revision: Option<Value>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_a_completed_operation_result() {
        // As the server writes `ToJson` (with `$type`), including fields added later.
        let value = json!({
            "$type": "Raven.Client.Documents.Operations.Revisions.EnforceConfigurationResult, Raven.Client",
            "Message": null,
            "ScannedRevisions": 5,
            "ScannedDocuments": 1,
            "LastProcessedEtags": {"db": 12},
            "EtagBarriersUsed": {"db": 20},
            "NodeTags": {"db": "A"},
            "Warnings": {},
            "RemovedRevisions": 3,
            "Future": true
        });
        let result: OperationResult = serde_json::from_value(value).unwrap();
        let enforce = EnforceConfigurationResult::try_from(&result).unwrap();
        assert_eq!(enforce.removed_revisions, 3);
        assert_eq!(enforce.scanned_revisions, 5);
        assert_eq!(enforce.scanned_documents, 1);
        assert_eq!(enforce.last_processed_etags["db"], 12);
        assert_eq!(enforce.etag_barriers_used["db"], 20);
        assert_eq!(enforce.node_tags["db"], "A");
        assert!(enforce.warnings.is_empty());
        assert_eq!(enforce.message, None);

        let adopt = AdoptOrphanedRevisionsResult::try_from(OperationResult::Other(
            json!({"AdoptedCount": 2, "Warnings": null, "Message": "done"}),
        ))
        .unwrap();
        assert_eq!(adopt.adopted_count, 2);
        assert_eq!(adopt.message.as_deref(), Some("done"));

        let revert =
            RevertResult::try_from(OperationResult::Other(json!({"RevertedDocuments": 4})))
                .unwrap();
        assert_eq!(revert.reverted_documents, 4);

        let bulk: OperationResult = serde_json::from_value(json!({
            "$type": "Raven.Client.Documents.Operations.BulkOperationResult, Raven.Client",
            "Total": 1
        }))
        .unwrap();
        assert!(matches!(
            EnforceConfigurationResult::try_from(bulk),
            Err(Error::InvalidOperation { .. })
        ));
        assert!(
            RevertResult::try_from(OperationResult::Other(json!({"RevertedDocuments": "x"})))
                .is_err()
        );
    }

    #[test]
    fn reads_an_included_revision() {
        let include: RevisionIncludeResult = serde_json::from_value(json!({
            "Id": "users/1",
            "ChangeVector": "A:1-x",
            "Before": "2024-01-02T03:04:05.0000000Z",
            "Revision": {"Name": "a"}
        }))
        .unwrap();
        assert_eq!(include.id.as_deref(), Some("users/1"));
        assert_eq!(include.change_vector.as_deref(), Some("A:1-x"));
        assert_eq!(
            include.before.unwrap().to_rfc3339(),
            "2024-01-02T03:04:05+00:00"
        );
        assert_eq!(include.revision.unwrap()["Name"], "a");
    }
}
