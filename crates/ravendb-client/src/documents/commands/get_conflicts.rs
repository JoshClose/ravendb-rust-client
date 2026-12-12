//! Port of `Raven.Client/Documents/Commands/GetConflictsCommand.cs` and
//! `GetConflictsResult.cs` (`GetConflictsResult`; the internal `GetConflictsPreviewResult`
//! belongs to the conflicts preview of the Studio).

use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, ServerNode};
use crate::util::escape_data_string;
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::Value;

/// `GET /databases/{db}/replication/conflicts?docId=…`: the conflicting versions of a
/// document.
#[derive(Debug, Clone)]
pub struct GetConflictsCommand {
    id: String,
    result: Option<GetConflictsResult>,
}

impl GetConflictsCommand {
    /// Port of `GetConflictsCommand(id)`.
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            result: None,
        }
    }
}

/// Port of `GetConflictsResult`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct GetConflictsResult {
    /// Port of `Id`.
    #[serde(default)]
    pub id: Option<String>,
    /// Port of `Results`: the conflicting versions.
    #[serde(
        default,
        deserialize_with = "crate::http::server_node::null_as_default"
    )]
    pub results: Vec<Conflict>,
    /// Port of `LargestEtag`: the etag of the latest conflict.
    #[serde(default)]
    pub largest_etag: i64,
    /// Port of `TotalResults`.
    #[serde(default)]
    pub total_results: i64,
}

/// Port of `GetConflictsResult.Conflict`: one conflicting version of the document.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct Conflict {
    /// Port of `LastModified`.
    #[serde(default, with = "crate::serde::date_time::option")]
    pub last_modified: Option<DateTime<Utc>>,
    /// Port of `ChangeVector`.
    #[serde(default)]
    pub change_vector: Option<String>,
    /// Port of `Doc`: the version's content (`None` for a deleted version).
    #[serde(default)]
    pub doc: Option<Value>,
}

impl RavenCommand for GetConflictsCommand {
    type Result = GetConflictsResult;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::get(format!(
            "{}/databases/{}/replication/conflicts?docId={}",
            node.url,
            node.database,
            escape_data_string(&self.id)
        )))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        let Some(response) = response else {
            return Err(Error::invalid_response());
        };
        self.result = Some(
            serde_json::from_slice(response)
                .map_err(|e| Error::deserialization("the conflicts", e))?,
        );
        Ok(())
    }

    fn into_result(self) -> GetConflictsResult {
        take_result(self.result, "GetConflictsCommand")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_conflicts() {
        let mut command = GetConflictsCommand::new("users/1");
        command
            .set_response(
                Some(br#"{"Id":"users/1","Results":[{"ChangeVector":"A:1-x","LastModified":"2024-01-02T03:04:05.0000000Z","Doc":{"Name":"a"}},{"ChangeVector":"B:1-y","Doc":null}],"LargestEtag":7,"TotalResults":2}"#),
                false,
            )
            .unwrap();
        let result = command.into_result();
        assert_eq!(result.results.len(), 2);
        assert_eq!(result.results[0].doc.as_ref().unwrap()["Name"], "a");
        assert!(result.results[1].doc.is_none());
        assert_eq!(result.largest_etag, 7);
        assert!(
            GetConflictsCommand::new("x")
                .set_response(None, false)
                .is_err()
        );
    }
}
