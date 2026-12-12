//! Port of `Raven.Client/Documents/Commands/GetRevisionsCommand.cs`, plus `BlittableArrayResult`
//! from `Raven.Client/Json/BlittableArrayResult.cs`.

use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, ServerNode};
use crate::util::escape_data_string;
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::Value;

/// Port of `BlittableArrayResult`: a page of raw documents, as revision and revisions-bin
/// requests return them.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct BlittableArrayResult {
    /// The documents, each with its `@metadata`. Revisions that don't exist are `null`.
    #[serde(deserialize_with = "crate::http::server_node::null_as_default")]
    pub results: Vec<Value>,
    /// The total number of results on the server, when it reports one.
    pub total_results: i64,
    /// The token for the next page, when the server pages with tokens (the revisions bin).
    pub continuation_token: Option<String>,
}

impl BlittableArrayResult {
    /// Parses a response body.
    pub(crate) fn parse(response: &[u8], what: &str) -> Result<Self> {
        serde_json::from_slice(response).map_err(|e| Error::deserialization(what, e))
    }
}

/// What a [`GetRevisionsCommand`] looks up.
#[derive(Debug, Clone, PartialEq)]
enum Target {
    Id(String),
    ChangeVector(String),
    ChangeVectors(Vec<String>),
}

/// `GET /databases/{db}/revisions?…`: revisions of a document (by its id, optionally paged or
/// as of a date) or revisions by their change vectors.
///
/// The result is `None` when the server answers 404 (C#'s `null` result). Build it with
/// [`by_id`](Self::by_id), [`before`](Self::before), [`by_change_vector`](Self::by_change_vector)
/// or [`by_change_vectors`](Self::by_change_vectors); [`metadata_only`](Self::metadata_only)
/// stands for C#'s optional `metadataOnly` argument.
#[derive(Debug, Clone)]
pub struct GetRevisionsCommand {
    target: Target,
    start: Option<i32>,
    page_size: Option<i32>,
    metadata_only: bool,
    before: Option<DateTime<Utc>>,
    result: Option<Option<BlittableArrayResult>>,
}

impl GetRevisionsCommand {
    fn new(target: Target) -> Self {
        Self {
            target,
            start: None,
            page_size: None,
            metadata_only: false,
            before: None,
            result: None,
        }
    }

    /// Port of `GetRevisionsCommand(id, start, pageSize, metadataOnly)`: the revisions of
    /// document `id`, newest first, skipping `start` and returning at most `page_size`.
    pub fn by_id(id: impl Into<String>, start: Option<i32>, page_size: Option<i32>) -> Self {
        let mut command = Self::new(Target::Id(id.into()));
        command.start = start;
        command.page_size = page_size;
        command
    }

    /// Port of `GetRevisionsCommand(id, before)`: the revision of document `id` that was
    /// current at `before`.
    pub fn before(id: impl Into<String>, before: DateTime<Utc>) -> Self {
        let mut command = Self::new(Target::Id(id.into()));
        command.before = Some(before);
        command
    }

    /// Port of `GetRevisionsCommand(changeVector, metadataOnly)`: the revision with this
    /// change vector.
    pub fn by_change_vector(change_vector: impl Into<String>) -> Self {
        Self::new(Target::ChangeVector(change_vector.into()))
    }

    /// Port of `GetRevisionsCommand(changeVectors, metadataOnly)`: the revisions with these
    /// change vectors, in the same order (`null` for one that doesn't exist).
    pub fn by_change_vectors<I, S>(change_vectors: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self::new(Target::ChangeVectors(
            change_vectors.into_iter().map(Into::into).collect(),
        ))
    }

    /// Port of the `metadataOnly` argument: return only each revision's `@metadata`.
    #[must_use]
    pub fn metadata_only(mut self, metadata_only: bool) -> Self {
        self.metadata_only = metadata_only;
        self
    }

    /// Port of `Id`: the document id, for the id-based constructors.
    pub fn id(&self) -> Option<&str> {
        match &self.target {
            Target::Id(id) => Some(id),
            _ => None,
        }
    }

    /// Port of `ChangeVector`: the change vector, for [`by_change_vector`](Self::by_change_vector).
    pub fn change_vector(&self) -> Option<&str> {
        match &self.target {
            Target::ChangeVector(change_vector) => Some(change_vector),
            _ => None,
        }
    }

    /// Port of `ChangeVectors`: the change vectors, for
    /// [`by_change_vectors`](Self::by_change_vectors).
    pub fn change_vectors(&self) -> Option<&[String]> {
        match &self.target {
            Target::ChangeVectors(change_vectors) => Some(change_vectors),
            _ => None,
        }
    }

    /// Port of `Before`: the date, for [`before`](Self::before).
    pub fn before_date(&self) -> Option<DateTime<Utc>> {
        self.before
    }

    /// Port of `GetRequestQueryString`: appends the query string after `/revisions?`.
    pub(crate) fn append_query_string(&self, url: &mut String) {
        match &self.target {
            Target::Id(id) => {
                url.push_str("&id=");
                url.push_str(&escape_data_string(id));
            }
            Target::ChangeVector(change_vector) => {
                url.push_str("&changeVector=");
                url.push_str(&escape_data_string(change_vector));
            }
            Target::ChangeVectors(change_vectors) => {
                for change_vector in change_vectors {
                    url.push_str("&changeVector=");
                    url.push_str(&escape_data_string(change_vector));
                }
            }
        }
        if let Some(before) = &self.before {
            url.push_str("&before=");
            url.push_str(&crate::serde::format_date_time(before));
        }
        if let Some(start) = self.start {
            url.push_str(&format!("&start={start}"));
        }
        if let Some(page_size) = self.page_size {
            url.push_str(&format!("&pageSize={page_size}"));
        }
        if self.metadata_only {
            url.push_str("&metadataOnly=true");
        }
    }
}

impl RavenCommand for GetRevisionsCommand {
    type Result = Option<BlittableArrayResult>;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        let mut url = format!("{}/databases/{}/revisions?", node.url, node.database);
        self.append_query_string(&mut url);
        Ok(RavenRequest::get(url))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = Some(match response {
            None => None,
            Some(response) => Some(BlittableArrayResult::parse(response, "the revisions")?),
        });
        Ok(())
    }

    fn into_result(self) -> Option<BlittableArrayResult> {
        take_result(self.result, "GetRevisionsCommand")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn url(command: &GetRevisionsCommand) -> String {
        command
            .create_request(&ServerNode::new("http://a", "db"))
            .unwrap()
            .url
    }

    #[test]
    fn exposes_what_it_looks_up() {
        let by_id = GetRevisionsCommand::by_id("users/1", Some(1), None);
        assert_eq!(by_id.id(), Some("users/1"));
        assert_eq!(by_id.change_vector(), None);
        let before = Utc.with_ymd_and_hms(2024, 1, 2, 3, 4, 5).unwrap();
        assert_eq!(
            GetRevisionsCommand::before("users/1", before).before_date(),
            Some(before)
        );
        assert_eq!(
            GetRevisionsCommand::by_change_vector("A:1").change_vector(),
            Some("A:1")
        );
        let many = GetRevisionsCommand::by_change_vectors(["A:1", "B:2"]);
        assert_eq!(
            many.change_vectors(),
            Some(&["A:1".to_owned(), "B:2".to_owned()][..])
        );
        assert_eq!(many.id(), None);
        assert_eq!(
            url(&many),
            "http://a/databases/db/revisions?&changeVector=A%3A1&changeVector=B%3A2"
        );
    }

    #[test]
    fn reads_results_and_not_found() {
        let mut command = GetRevisionsCommand::by_id("users/1", None, None);
        command
            .set_response(
                Some(br#"{"Results":[{"Name":"a","@metadata":{}},null],"TotalResults":7}"#),
                false,
            )
            .unwrap();
        let result = command.into_result().unwrap();
        assert_eq!(result.results.len(), 2);
        assert_eq!(result.results[0]["Name"], "a");
        assert!(result.results[1].is_null());
        assert_eq!(result.total_results, 7);
        assert_eq!(result.continuation_token, None);

        let mut command = GetRevisionsCommand::by_change_vector("A:1");
        command.set_response(None, false).unwrap();
        assert_eq!(command.into_result(), None);

        let mut command = GetRevisionsCommand::by_change_vector("A:1");
        command
            .set_response(Some(br#"{"Results":null}"#), true)
            .unwrap();
        assert!(command.into_result().unwrap().results.is_empty());

        let mut command = GetRevisionsCommand::by_change_vector("A:1");
        assert!(command.set_response(Some(b"[1]"), false).is_err());
    }
}
