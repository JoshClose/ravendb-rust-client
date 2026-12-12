//! Port of `Raven.Client/Documents/Session/Operations/Lazy/LazyRevisionOperation.cs`.

use super::get_revision_operation::GetRevisionOperation;
use crate::documents::commands::BlittableArrayResult;
use crate::documents::commands::multi_get::{GetRequest, GetResponse};
use crate::documents::session::document::Document;
use crate::documents::session::operations::lazy::{DocMap, LazyOperation, LazySlot};
use crate::documents::session::{AdvancedSessionOperations, Doc};
use crate::exceptions::Result;
use serde_json::{Map, Value};
use std::sync::Arc;

/// Port of `LazyRevisionOperation<T>.Mode`, with the slot each mode's result goes to.
pub(crate) enum Mode<T> {
    /// `Single`: one revision.
    Single(Arc<LazySlot<Option<Doc<T>>>>),
    /// `Multi`: the revisions of a document.
    Multi(Arc<LazySlot<Vec<Doc<T>>>>),
    /// `Map`: revisions by change vector.
    Map(Arc<LazySlot<DocMap<T>>>),
    /// `ListOfMetadata`: the metadata of a document's revisions.
    ListOfMetadata(Arc<LazySlot<Vec<Map<String, Value>>>>),
}

/// Port of `LazyRevisionOperation<T>`.
pub(crate) struct LazyRevisionOperation<T> {
    operation: GetRevisionOperation,
    mode: Mode<T>,
}

impl<T: Document> LazyRevisionOperation<T> {
    pub(crate) fn new(operation: GetRevisionOperation, mode: Mode<T>) -> Self {
        Self { operation, mode }
    }

    /// The `?…` query of the revisions request (C#'s `GetRequestQueryString`).
    pub(crate) fn query(&self) -> String {
        let mut query = String::from("?");
        self.operation.command().append_query_string(&mut query);
        query
    }

    fn set_results(&mut self, session: &mut AdvancedSessionOperations) -> Result<()> {
        match &self.mode {
            Mode::Single(slot) => slot.set(self.operation.revision_result(session)?),
            Mode::Multi(slot) => slot.set(self.operation.revisions_for(session)?),
            Mode::Map(slot) => slot.set(self.operation.revisions(session)?),
            Mode::ListOfMetadata(slot) => slot.set(self.operation.revisions_metadata_for()),
        }
        Ok(())
    }
}

impl<T: Document> LazyOperation for LazyRevisionOperation<T> {
    fn create_request(
        &mut self,
        _session: &mut AdvancedSessionOperations,
    ) -> Result<Option<GetRequest>> {
        Ok(Some(
            GetRequest::new("/revisions")
                .method(http::Method::GET)
                .query(self.query()),
        ))
    }

    fn handle_response(
        &mut self,
        session: &mut AdvancedSessionOperations,
        response: &GetResponse,
    ) -> Result<()> {
        // C# leaves the result unset (`default`) without a body; here the empty result
        // gives the same values. A 404 (no such revisions) has no result either.
        let result: Option<BlittableArrayResult> =
            if response.status_code == http::StatusCode::NOT_FOUND {
                None
            } else {
                response.result_as()?
            };
        self.operation.set_result(result);
        self.set_results(session)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_the_query_like_csharp() {
        let slot = LazySlot::<Vec<Doc<serde_json::Value>>>::new();
        let operation = LazyRevisionOperation::new(
            GetRevisionOperation::for_id("users/1", Some(0), Some(25), false),
            Mode::Multi(slot),
        );
        assert_eq!(operation.query(), "?&id=users%2F1&start=0&pageSize=25");

        let slot = LazySlot::new();
        let operation = LazyRevisionOperation::<serde_json::Value>::new(
            GetRevisionOperation::by_change_vectors(vec!["A:1-x".to_owned(), "A:2-x".to_owned()]),
            Mode::Map(slot),
        );
        assert_eq!(
            operation.query(),
            "?&changeVector=A%3A1-x&changeVector=A%3A2-x"
        );
    }
}
