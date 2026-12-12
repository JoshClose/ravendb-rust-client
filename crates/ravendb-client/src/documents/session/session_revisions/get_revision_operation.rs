//! Port of `Raven.Client/Documents/Session/Operations/GetRevisionOperation.cs`
//! (`GetRevisionOperation` and `GetRevisionsCountOperation`).

use super::{change_vector_key, ticks};
use crate::documents::commands::{BlittableArrayResult, GetRevisionsCommand};
use crate::documents::session::document::Document;
use crate::documents::session::{AdvancedSessionOperations, Doc};
use crate::exceptions::{Error, Result};
use crate::http::{RavenCommand, RavenRequest, ServerNode};
use crate::util::escape_data_string;
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{Map, Value};
use std::collections::HashMap;

/// Port of `GetRevisionOperation`: builds the revisions request (none when the session's
/// included revisions already answer it) and turns its result into entities.
#[derive(Debug, Clone)]
pub(crate) struct GetRevisionOperation {
    command: GetRevisionsCommand,
    result: Option<BlittableArrayResult>,
}

impl GetRevisionOperation {
    /// Port of `GetRevisionOperation(session, id, start, pageSize, metadataOnly)`.
    pub(crate) fn for_id(
        id: &str,
        start: Option<i32>,
        page_size: Option<i32>,
        metadata_only: bool,
    ) -> Self {
        Self::new(GetRevisionsCommand::by_id(id, start, page_size).metadata_only(metadata_only))
    }

    /// Port of `GetRevisionOperation(session, id, before)`.
    pub(crate) fn before(id: &str, before: DateTime<Utc>) -> Self {
        Self::new(GetRevisionsCommand::before(id, before))
    }

    /// Port of `GetRevisionOperation(session, changeVector)`.
    pub(crate) fn by_change_vector(change_vector: &str) -> Self {
        Self::new(GetRevisionsCommand::by_change_vector(change_vector))
    }

    /// Port of `GetRevisionOperation(session, changeVectors)`.
    pub(crate) fn by_change_vectors(change_vectors: Vec<String>) -> Self {
        Self::new(GetRevisionsCommand::by_change_vectors(change_vectors))
    }

    fn new(command: GetRevisionsCommand) -> Self {
        Self {
            command,
            result: None,
        }
    }

    /// Port of `Command`.
    pub(crate) fn command(&self) -> &GetRevisionsCommand {
        &self.command
    }

    /// Port of `CreateRequest`: `None` when the included revisions have the answer.
    pub(crate) fn create_request(
        &self,
        session: &AdvancedSessionOperations,
    ) -> Option<GetRevisionsCommand> {
        let included = &session.included_revisions;
        if let Some(change_vectors) = self.command.change_vectors() {
            return (!included.has_all_change_vectors(change_vectors))
                .then(|| self.command.clone());
        }
        if let Some(change_vector) = self.command.change_vector() {
            return (!included.has_all_change_vectors(&[change_vector.to_owned()]))
                .then(|| self.command.clone());
        }
        if let (Some(id), Some(before)) = (self.command.id(), self.command.before_date()) {
            return (!included.has_revision_before(id, before)).then(|| self.command.clone());
        }
        Some(self.command.clone())
    }

    /// Port of `SetResult` (a 404 counts as no revisions).
    pub(crate) fn set_result(&mut self, result: Option<BlittableArrayResult>) {
        self.result = Some(result.unwrap_or_default());
    }

    /// Port of the private `GetRevision<T>(document)`.
    fn revision<T: Document>(
        session: &mut AdvancedSessionOperations,
        document: Option<&Value>,
    ) -> Result<Option<Doc<T>>> {
        match document {
            Some(document) if document.is_object() => {
                session.track_revision(document.clone()).map(Some)
            }
            _ => Ok(None),
        }
    }

    /// Port of `GetRevisionsFor<T>()`.
    pub(crate) fn revisions_for<T: Document>(
        &self,
        session: &mut AdvancedSessionOperations,
    ) -> Result<Vec<Doc<T>>> {
        let Some(result) = &self.result else {
            return Ok(Vec::new());
        };
        let mut revisions = Vec::with_capacity(result.results.len());
        for document in &result.results {
            if let Some(revision) = Self::revision(session, Some(document))? {
                revisions.push(revision);
            }
        }
        Ok(revisions)
    }

    /// Port of `GetRevisionsMetadataFor()`.
    pub(crate) fn revisions_metadata_for(&self) -> Vec<Map<String, Value>> {
        let Some(result) = &self.result else {
            return Vec::new();
        };
        result
            .results
            .iter()
            .map(|revision| {
                revision
                    .get(crate::constants::documents::metadata::KEY)
                    .and_then(Value::as_object)
                    .cloned()
                    .unwrap_or_default()
            })
            .collect()
    }

    /// Port of `GetRevision<T>()`: from the result, or from the included revisions when no
    /// request was needed.
    pub(crate) fn revision_result<T: Document>(
        &self,
        session: &mut AdvancedSessionOperations,
    ) -> Result<Option<Doc<T>>> {
        let Some(result) = &self.result else {
            let document = {
                let included = &session.included_revisions;
                let by_change_vector = self
                    .command
                    .change_vectors()
                    .into_iter()
                    .flatten()
                    .map(String::as_str)
                    .chain(self.command.change_vector())
                    .find_map(|change_vector| {
                        included
                            .by_change_vector
                            .get(&change_vector_key(change_vector))
                    });
                let by_date = || {
                    let id = self.command.id()?;
                    let before = self.command.before_date()?;
                    included
                        .by_date_time_before
                        .get(&crate::documents::session::in_memory_document_session_operations::id_key(id))?
                        .get(&ticks(before))
                };
                by_change_vector.or_else(by_date).cloned()
            };
            return Self::revision(session, document.as_ref());
        };
        Self::revision(session, result.results.first())
    }

    /// Port of `GetRevisions<T>()`: by change vector, `None` for those that don't exist.
    pub(crate) fn revisions<T: Document>(
        &self,
        session: &mut AdvancedSessionOperations,
    ) -> Result<HashMap<String, Option<Doc<T>>>> {
        let change_vectors = self.command.change_vectors().unwrap_or_default().to_vec();
        let mut results = HashMap::with_capacity(change_vectors.len());
        let Some(result) = &self.result else {
            for change_vector in change_vectors {
                let document = session
                    .included_revisions
                    .by_change_vector
                    .get(&change_vector_key(&change_vector))
                    .cloned();
                if let Some(document) = document {
                    let revision = Self::revision(session, Some(&document))?;
                    results.insert(change_vector, revision);
                }
            }
            return Ok(results);
        };
        for (index, change_vector) in change_vectors.into_iter().enumerate() {
            let revision = Self::revision(session, result.results.get(index))?;
            results.insert(change_vector, revision);
        }
        Ok(results)
    }
}

/// Port of `GetRevisionsCountOperation.GetRevisionsCountCommand`:
/// `GET /databases/{db}/revisions/count?&id=…`.
#[derive(Debug, Clone)]
pub(crate) struct GetRevisionsCountCommand {
    id: String,
    result: Option<i64>,
}

impl GetRevisionsCountCommand {
    pub(crate) fn new(id: &str) -> Result<Self> {
        if id.is_empty() {
            return Err(Error::invalid_argument("id cannot be null"));
        }
        Ok(Self {
            id: id.to_owned(),
            result: None,
        })
    }
}

/// Port of `DocumentRevisionsCount`.
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct DocumentRevisionsCount {
    #[serde(default)]
    revisions_count: i64,
}

impl RavenCommand for GetRevisionsCountCommand {
    type Result = i64;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::get(format!(
            "{}/databases/{}/revisions/count?&id={}",
            node.url,
            node.database,
            escape_data_string(&self.id)
        )))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = Some(match response {
            Some(body) => {
                serde_json::from_slice::<DocumentRevisionsCount>(body)
                    .map_err(|e| Error::deserialization("DocumentRevisionsCount", e))?
                    .revisions_count
            }
            None => 0,
        });
        Ok(())
    }

    fn into_result(self) -> i64 {
        self.result.unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_revisions_like_csharp() {
        let node = ServerNode::new("http://127.0.0.1:8080", "db");
        let mut command = GetRevisionsCountCommand::new("users/1 é").unwrap();
        assert_eq!(
            command.create_request(&node).unwrap().url,
            "http://127.0.0.1:8080/databases/db/revisions/count?&id=users%2F1%20%C3%A9"
        );
        command
            .set_response(Some(br#"{"RevisionsCount":3}"#), false)
            .unwrap();
        assert_eq!(command.into_result(), 3);
        assert!(GetRevisionsCountCommand::new("").is_err());
    }
}
