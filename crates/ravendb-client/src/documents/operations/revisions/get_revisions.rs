//! Port of `GetRevisionsOperation.cs` (with its `Parameters`) and `RevisionsResult.cs`
//! (`Raven.Client.Documents.Operations.Revisions`).

use crate::documents::DocumentStore;
use crate::documents::commands::GetRevisionsCommand;
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::Operation;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{HttpCache, RavenCommand, RavenRequest, ServerNode};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::fmt;
use std::marker::PhantomData;

/// Port of `RevisionsResult<T>`: a page of a document's revisions.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct RevisionsResult<T> {
    /// Port of `Results`: the revisions, newest first.
    pub results: Vec<T>,
    /// Port of `TotalResults`: how many revisions the document has.
    pub total_results: i32,
}

/// Port of `GetRevisionsOperation<T>.Parameters`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct GetRevisionsParameters {
    /// Port of `Id`: the document id (required).
    pub id: String,
    /// Port of `Start`: how many revisions to skip.
    pub start: Option<i32>,
    /// Port of `PageSize`: how many revisions to return at most.
    pub page_size: Option<i32>,
}

impl GetRevisionsParameters {
    /// All revisions of document `id`.
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            ..Self::default()
        }
    }

    /// Sets [`start`](Self::start).
    #[must_use]
    pub fn start(mut self, start: i32) -> Self {
        self.start = Some(start);
        self
    }

    /// Sets [`page_size`](Self::page_size).
    #[must_use]
    pub fn page_size(mut self, page_size: i32) -> Self {
        self.page_size = Some(page_size);
        self
    }

    /// Port of `Validate`.
    fn validate(&self) -> Result<()> {
        if self.id.is_empty() {
            return Err(Error::invalid_argument("Id cannot be null or empty"));
        }
        Ok(())
    }
}

/// Port of `GetRevisionsOperation<T>`: a page of a document's revisions, each deserialized as
/// `T` (use [`serde_json::Value`] for the raw documents with their `@metadata`).
///
/// Send it with `store.operations().send(…)`. The result is `None` when the server has no
/// revisions for the document (C#'s `null`). An empty id fails when the operation is sent.
pub struct GetRevisionsOperation<T> {
    parameters: GetRevisionsParameters,
    entity: PhantomData<fn() -> T>,
}

impl<T> GetRevisionsOperation<T> {
    /// Port of `GetRevisionsOperation(id)`: every revision of document `id`.
    pub fn new(id: impl Into<String>) -> Self {
        Self::with_parameters(GetRevisionsParameters::new(id))
    }

    /// Port of `GetRevisionsOperation(parameters)`.
    pub fn with_parameters(parameters: GetRevisionsParameters) -> Self {
        Self {
            parameters,
            entity: PhantomData,
        }
    }

    /// Port of the `start` argument of `GetRevisionsOperation(id, start, pageSize)`.
    #[must_use]
    pub fn start(mut self, start: i32) -> Self {
        self.parameters.start = Some(start);
        self
    }

    /// Port of the `pageSize` argument of `GetRevisionsOperation(id, start, pageSize)`.
    #[must_use]
    pub fn page_size(mut self, page_size: i32) -> Self {
        self.parameters.page_size = Some(page_size);
        self
    }
}

impl<T> Clone for GetRevisionsOperation<T> {
    fn clone(&self) -> Self {
        Self::with_parameters(self.parameters.clone())
    }
}

impl<T> fmt::Debug for GetRevisionsOperation<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GetRevisionsOperation")
            .field("parameters", &self.parameters)
            .finish()
    }
}

impl<T: DeserializeOwned + Send + 'static> Operation for GetRevisionsOperation<T> {
    type Command = GetRevisionsResultCommand<T>;

    fn get_command(
        &self,
        _store: &DocumentStore,
        _conventions: &DocumentConventions,
        _cache: &HttpCache,
    ) -> Result<GetRevisionsResultCommand<T>> {
        self.parameters.validate()?;
        Ok(GetRevisionsResultCommand {
            command: GetRevisionsCommand::by_id(
                self.parameters.id.clone(),
                self.parameters.start,
                self.parameters.page_size,
            ),
            result: None,
        })
    }
}

/// Port of `GetRevisionsResultCommand` (private in C#): a [`GetRevisionsCommand`] by id whose
/// revisions are deserialized as `T`.
pub struct GetRevisionsResultCommand<T> {
    command: GetRevisionsCommand,
    result: Option<Option<RevisionsResult<T>>>,
}

impl<T> fmt::Debug for GetRevisionsResultCommand<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GetRevisionsResultCommand")
            .field("command", &self.command)
            .finish_non_exhaustive()
    }
}

/// The parts of the response C# reads.
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct RawRevisionsResult {
    results: Option<Vec<Value>>,
    #[serde(default)]
    total_results: i32,
}

/// Port of `GetRevisionsResultCommand.SetResponse`: `None` without a `Results` array; `null`
/// revisions are skipped.
fn read_revisions<T: DeserializeOwned>(response: &[u8]) -> Result<Option<RevisionsResult<T>>> {
    let raw: RawRevisionsResult =
        serde_json::from_slice(response).map_err(|e| Error::deserialization("the revisions", e))?;
    let Some(revisions) = raw.results else {
        return Ok(None);
    };
    let results = revisions
        .into_iter()
        .filter(|revision| !revision.is_null())
        .map(|revision| {
            serde_json::from_value(revision).map_err(|e| Error::deserialization("a revision", e))
        })
        .collect::<Result<Vec<T>>>()?;
    Ok(Some(RevisionsResult {
        results,
        total_results: raw.total_results,
    }))
}

impl<T: DeserializeOwned + Send> RavenCommand for GetRevisionsResultCommand<T> {
    type Result = Option<RevisionsResult<T>>;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        self.command.create_request(node)
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = Some(match response {
            None => None,
            Some(response) => read_revisions(response)?,
        });
        Ok(())
    }

    fn into_result(self) -> Option<RevisionsResult<T>> {
        take_result(self.result, "GetRevisionsResultCommand")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[derive(Debug, PartialEq, Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct User {
        name: Option<String>,
    }

    #[test]
    fn deserializes_revisions_and_skips_missing_ones() {
        let response = json!({
            "Results": [
                {"Name": "b", "@metadata": {"@change-vector": "A:2"}},
                null,
                {"Name": null, "@metadata": {}}
            ],
            "TotalResults": 3
        })
        .to_string();
        let result = read_revisions::<User>(response.as_bytes())
            .unwrap()
            .unwrap();
        assert_eq!(result.total_results, 3);
        assert_eq!(
            result.results,
            vec![
                User {
                    name: Some("b".into())
                },
                User { name: None }
            ]
        );
        assert_eq!(read_revisions::<User>(b"{}").unwrap(), None);
        assert_eq!(
            read_revisions::<User>(br#"{"Results":null,"TotalResults":0}"#).unwrap(),
            None
        );
        assert!(read_revisions::<User>(br#"{"Results":[1]}"#).is_err());
        let raw = read_revisions::<Value>(br#"{"Results":[{"A":1}]}"#)
            .unwrap()
            .unwrap();
        assert_eq!(raw.total_results, 0);
        assert_eq!(raw.results[0]["A"], 1);
    }

    #[test]
    fn a_missing_body_is_no_result() {
        let operation = GetRevisionsOperation::<User>::new("users/1")
            .start(1)
            .page_size(2);
        let mut command = crate::documents::operations::fixture_support::operation(&operation);
        command.set_response(None, false).unwrap();
        assert_eq!(command.into_result(), None);
        assert!(format!("{operation:?}").contains("users/1"));
        assert!(format!("{:?}", operation.clone()).contains("page_size: Some(2)"));
    }
}
