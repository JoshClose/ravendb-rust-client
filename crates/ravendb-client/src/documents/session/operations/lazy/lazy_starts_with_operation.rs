//! Port of `Raven.Client/Documents/Session/Operations/Lazy/LazyStartsWithOperation.cs`.

use super::{DocMap, LazyOperation, LazySlot};
use crate::documents::commands::GetDocumentsResult;
use crate::documents::commands::multi_get::{GetRequest, GetResponse};
use crate::documents::session::document::Document;
use crate::documents::session::{AdvancedSessionOperations, Doc};
use crate::exceptions::Result;
use crate::util::escape_data_string;
use std::collections::HashMap;
use std::marker::PhantomData;
use std::sync::Arc;

/// Port of `LazyStartsWithOperation<T>`.
pub(crate) struct LazyStartsWithOperation<T> {
    pub(crate) id_prefix: String,
    pub(crate) matches: Option<String>,
    pub(crate) exclude: Option<String>,
    pub(crate) start: i32,
    pub(crate) page_size: i32,
    pub(crate) start_after: Option<String>,
    pub(crate) slot: Option<Arc<LazySlot<DocMap<T>>>>,
    _type: PhantomData<fn() -> T>,
}

impl<T> LazyStartsWithOperation<T> {
    /// With C#'s defaults: `start` 0, `pageSize` 25.
    pub(crate) fn new(id_prefix: String) -> Self {
        Self {
            id_prefix,
            matches: None,
            exclude: None,
            start: 0,
            page_size: 25,
            start_after: None,
            slot: None,
            _type: PhantomData,
        }
    }

    /// The query string, as C# formats it (`startAfter` unescaped).
    pub(crate) fn query(&self) -> String {
        format!(
            "?startsWith={}&matches={}&exclude={}&start={}&pageSize={}&startAfter={}",
            escape_data_string(&self.id_prefix),
            escape_data_string(self.matches.as_deref().unwrap_or_default()),
            escape_data_string(self.exclude.as_deref().unwrap_or_default()),
            self.start,
            self.page_size,
            self.start_after.as_deref().unwrap_or_default(),
        )
    }
}

impl<T: Document> LazyOperation for LazyStartsWithOperation<T> {
    fn create_request(
        &mut self,
        _session: &mut AdvancedSessionOperations,
    ) -> Result<Option<GetRequest>> {
        Ok(Some(GetRequest::new("/docs").query(self.query())))
    }

    fn handle_response(
        &mut self,
        session: &mut AdvancedSessionOperations,
        response: &GetResponse,
    ) -> Result<()> {
        let result: GetDocumentsResult = response.result_as()?.unwrap_or_default();
        let mut final_results = HashMap::new();
        for document in result.results.iter().filter(|d| !d.is_null()) {
            if session.no_tracking {
                let doc: Doc<T> = session.track_entity(document.clone(), true)?;
                if let Some(id) = doc.id() {
                    final_results.insert(id, Some(doc));
                }
                continue;
            }
            let id = session.add_loaded_document(document)?;
            // `None` for a document deleted in the session.
            let doc = session.get_tracked_document(&id)?;
            final_results.insert(id, doc);
        }
        if let Some(slot) = &self.slot {
            slot.set(final_results);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_the_query_like_csharp() {
        let mut operation = LazyStartsWithOperation::<serde_json::Value>::new("users/".to_owned());
        operation.matches = Some("j*|k?".to_owned());
        operation.start_after = Some("users/1".to_owned());
        assert_eq!(
            operation.query(),
            "?startsWith=users%2F&matches=j%2A%7Ck%3F&exclude=&start=0&pageSize=25&startAfter=users/1"
        );
    }
}
