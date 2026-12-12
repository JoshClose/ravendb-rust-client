//! Port of `Raven.Client/Documents/Commands/ExplainQueryCommand.cs`.

use crate::documents::queries::IndexQuery;
use crate::exceptions::{Error, Result};
use crate::http::{RavenCommand, RavenRequest, RequestBody, ServerNode};
use serde::Deserialize;

/// Port of `ExplainQueryCommand.ExplainQueryResult`: why the query optimizer chose an index.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct ExplainQueryResult {
    /// Port of `Index`: the index considered.
    pub index: Option<String>,
    /// Port of `Reason`.
    pub reason: Option<String>,
}

/// Port of `ExplainQueryCommand`: `POST /databases/{db}/queries?debug=explain`, which
/// reports which index a dynamic query would use, and why.
#[derive(Debug, Clone)]
pub struct ExplainQueryCommand {
    body: RequestBody,
    result: Option<Vec<ExplainQueryResult>>,
}

impl ExplainQueryCommand {
    /// Port of `ExplainQueryCommand(conventions, indexQuery)`.
    pub fn new(index_query: &IndexQuery) -> Result<Self> {
        Ok(Self {
            body: RequestBody::json(index_query)?,
            result: None,
        })
    }
}

impl RavenCommand for ExplainQueryCommand {
    type Result = Option<Vec<ExplainQueryResult>>;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::post(format!(
            "{}/databases/{}/queries?debug=explain",
            node.url, node.database
        ))
        .with_body(self.body.clone()))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        let Some(response) = response else {
            self.result = None;
            return Ok(());
        };
        #[derive(Deserialize)]
        struct Response {
            #[serde(rename = "Results")]
            results: Option<Vec<ExplainQueryResult>>,
        }
        let response: Response = serde_json::from_slice(response)
            .map_err(|e| Error::deserialization("the explain query result", e))?;
        let Some(results) = response.results else {
            return Err(Error::invalid_response());
        };
        self.result = Some(results);
        Ok(())
    }

    fn into_result(self) -> Option<Vec<ExplainQueryResult>> {
        self.result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_results() {
        let mut command = ExplainQueryCommand::new(&IndexQuery::new("from Users")).unwrap();
        let request = command
            .create_request(&ServerNode::new("http://a", "db"))
            .unwrap();
        assert_eq!(request.url, "http://a/databases/db/queries?debug=explain");
        command
            .set_response(
                Some(br#"{"IndexName":"Auto/Users","Results":[{"Index":"Auto/Users","Reason":"x"}]}"#),
                false,
            )
            .unwrap();
        let results = command.into_result().unwrap();
        assert_eq!(results[0].index.as_deref(), Some("Auto/Users"));
        let mut command = ExplainQueryCommand::new(&IndexQuery::new("from Users")).unwrap();
        assert!(command.set_response(Some(b"{}"), false).is_err());
    }
}
