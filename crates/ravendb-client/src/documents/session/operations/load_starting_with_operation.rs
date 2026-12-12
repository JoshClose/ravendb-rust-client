//! Port of `Raven.Client/Documents/Session/Operations/LoadStartingWithOperation.cs`.

use crate::documents::commands::{GetDocumentsCommand, GetDocumentsResult};
use crate::documents::session::document::Document;
use crate::documents::session::{AdvancedSessionOperations, Doc};
use crate::exceptions::Result;

/// Port of `LoadStartingWithOperation`.
#[derive(Debug, Default)]
pub(crate) struct LoadStartingWithOperation {
    pub(crate) id_prefix: String,
    pub(crate) matches: Option<String>,
    pub(crate) start: i32,
    pub(crate) page_size: i32,
    pub(crate) exclude: Option<String>,
    pub(crate) start_after: Option<String>,
    returned_ids: Vec<String>,
    results: Option<GetDocumentsResult>,
}

impl LoadStartingWithOperation {
    /// Port of `WithStartWith`.
    pub(crate) fn new(id_prefix: String) -> Self {
        Self {
            id_prefix,
            page_size: 25,
            ..Self::default()
        }
    }

    /// Port of `CreateRequest`.
    pub(crate) fn create_request(
        &self,
        session: &mut AdvancedSessionOperations,
    ) -> Result<GetDocumentsCommand> {
        session.increment_request_count()?;
        // C# 7.2 logs this at debug level (6.2 at info).
        tracing::debug!(start_with = %self.id_prefix, "requesting documents");
        let mut command =
            GetDocumentsCommand::starts_with(self.id_prefix.clone(), self.start, self.page_size);
        if let Some(matches) = &self.matches {
            command = command.matches(matches.clone());
        }
        if let Some(exclude) = &self.exclude {
            command = command.exclude(exclude.clone());
        }
        if let Some(start_after) = &self.start_after {
            command = command.start_after(start_after.clone());
        }
        Ok(command)
    }

    /// Port of `SetResult`.
    pub(crate) fn set_result(
        &mut self,
        session: &mut AdvancedSessionOperations,
        result: Option<GetDocumentsResult>,
    ) -> Result<()> {
        if session.no_tracking {
            self.results = result;
            return Ok(());
        }
        let Some(result) = result else {
            return Ok(());
        };
        for document in result.results.iter().filter(|d| !d.is_null()) {
            let id = session.add_loaded_document(document)?;
            self.returned_ids.push(id);
        }
        Ok(())
    }

    /// Port of `GetDocuments<T>()`. Documents deleted in the session are left out (C# returns
    /// `null` entries for them).
    pub(crate) fn get_documents<T: Document>(
        &self,
        session: &mut AdvancedSessionOperations,
    ) -> Result<Vec<Doc<T>>> {
        if session.no_tracking {
            let Some(results) = &self.results else {
                return Ok(Vec::new());
            };
            return results
                .results
                .iter()
                .filter(|d| !d.is_null())
                .map(|document| session.track_entity(document.clone(), true))
                .collect();
        }
        let mut documents = Vec::with_capacity(self.returned_ids.len());
        for id in &self.returned_ids {
            if let Some(doc) = session.get_tracked_document(id)? {
                documents.push(doc);
            }
        }
        Ok(documents)
    }
}
