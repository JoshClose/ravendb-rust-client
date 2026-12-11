//! Port of `Raven.Client/Documents/Commands/GetDocumentsCommand.cs` and
//! `GetDocumentsResult.cs`.
//!
//! Phase 1 has loading one document by id, with includes and `metadataOnly`. The other
//! constructors (several ids with the POST fallback and `loadHash`, paging, `startsWith`,
//! counter, time series, revision and compare-exchange includes, cluster-wide transaction
//! mode) are added by the raw-commands work (agent c).

use crate::exceptions::{Error, Result};
use crate::http::{RavenCommand, RavenRequest, ServerNode};
use crate::util::escape_data_string;
use serde::Deserialize;
use serde_json::{Map, Value};

/// Port of `GetDocumentsResult`: the documents and what was included with them.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct GetDocumentsResult {
    /// Included documents by id.
    #[serde(
        default,
        deserialize_with = "crate::http::server_node::null_as_default"
    )]
    pub includes: Map<String, Value>,
    /// The documents, each with its `@metadata`; `null` for ids that don't exist.
    #[serde(
        default,
        deserialize_with = "crate::http::server_node::null_as_default"
    )]
    pub results: Vec<Value>,
    /// Included counters.
    #[serde(default)]
    pub counter_includes: Option<Value>,
    /// Included revisions.
    #[serde(default)]
    pub revision_includes: Option<Value>,
    /// Included time series.
    #[serde(default)]
    pub time_series_includes: Option<Value>,
    /// Included compare-exchange values.
    #[serde(default)]
    pub compare_exchange_value_includes: Option<Value>,
    /// Deprecated upstream ("Will be removed in next major version of the product.").
    #[serde(default)]
    pub next_page_start: i32,
}

/// `GET /databases/{db}/docs?id=…`: loads documents. The result is `None` when the server
/// answers 404 (the document doesn't exist).
#[derive(Debug, Clone)]
pub struct GetDocumentsCommand {
    id: String,
    includes: Vec<String>,
    metadata_only: bool,
    result: Option<GetDocumentsResult>,
}

impl GetDocumentsCommand {
    /// Port of `GetDocumentsCommand(string id, string[] includes, bool metadataOnly)` with no
    /// includes.
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            includes: Vec::new(),
            metadata_only: false,
            result: None,
        }
    }

    /// Also loads the documents referenced by these paths.
    pub fn includes<I, S>(mut self, includes: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.includes = includes.into_iter().map(Into::into).collect();
        self
    }

    /// Loads only the metadata.
    pub fn metadata_only(mut self, metadata_only: bool) -> Self {
        self.metadata_only = metadata_only;
        self
    }
}

impl RavenCommand for GetDocumentsCommand {
    type Result = Option<GetDocumentsResult>;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        let mut url = format!("{}/databases/{}/docs?", node.url, node.database);
        if self.metadata_only {
            url.push_str("&metadataOnly=true");
        }
        for include in &self.includes {
            url.push_str("&include=");
            url.push_str(&escape_data_string(include));
        }
        url.push_str("&id=");
        url.push_str(&escape_data_string(&self.id));
        Ok(RavenRequest::get(url))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = match response {
            None => None,
            Some(body) => Some(
                serde_json::from_slice(body)
                    .map_err(|e| Error::deserialization("the documents", e))?,
            ),
        };
        Ok(())
    }

    fn into_result(self) -> Option<GetDocumentsResult> {
        self.result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_the_url_like_csharp() {
        let node = ServerNode::new("http://127.0.0.1:8080", "db");
        let request = GetDocumentsCommand::new("users/1 é")
            .includes(["Address.City", "Friends[]"])
            .metadata_only(true)
            .create_request(&node)
            .unwrap();
        assert_eq!(request.method, http::Method::GET);
        assert_eq!(
            request.url,
            "http://127.0.0.1:8080/databases/db/docs?&metadataOnly=true&include=Address.City&include=Friends%5B%5D&id=users%2F1%20%C3%A9"
        );
        assert!(request.body.is_none());
    }

    #[test]
    fn reads_results_and_not_found() {
        let mut command = GetDocumentsCommand::new("users/1");
        command
            .set_response(
                Some(br#"{"Results":[{"Name":"John","@metadata":{"@id":"users/1","@change-vector":"A:1"}}],"Includes":{}}"#),
                false,
            )
            .unwrap();
        let result = command.into_result().unwrap();
        assert_eq!(result.results.len(), 1);
        assert_eq!(result.results[0]["Name"], "John");
        assert!(result.includes.is_empty());

        let mut command = GetDocumentsCommand::new("users/2");
        command.set_response(None, false).unwrap();
        assert_eq!(command.into_result(), None);
    }
}
