//! Port of `Raven.Client/Documents/Session/Operations/LoadOperation.cs` (document includes;
//! counter, time-series, revision and compare-exchange includes are added by those features).

use crate::documents::commands::{GetDocumentsCommand, GetDocumentsResult};
use crate::documents::session::document::Document;
use crate::documents::session::in_memory_document_session_operations::id_key;
use crate::documents::session::{AdvancedSessionOperations, Doc};
use crate::exceptions::{Error, Result};
use std::collections::{HashMap, HashSet};

/// Port of `LoadOperation`.
#[derive(Debug)]
pub(crate) struct LoadOperation {
    ids: Vec<String>,
    includes: Vec<String>,
    results_set: bool,
    /// The results, kept for no-tracking sessions (C#'s `_results`).
    results: Option<GetDocumentsResult>,
}

impl LoadOperation {
    /// Port of `ById`/`ByIds` and `WithIncludes`: blank ids are dropped and duplicates (in
    /// any case) sent once.
    pub(crate) fn new(
        session: &AdvancedSessionOperations,
        ids: Vec<String>,
        includes: Vec<String>,
    ) -> Result<Self> {
        if !includes.is_empty() {
            session.assert_no_includes_in_non_tracking_session()?;
        }
        let mut seen = HashSet::new();
        let ids = ids
            .into_iter()
            .filter(|id| !id.trim().is_empty())
            .filter(|id| seen.insert(id_key(id)))
            .collect();
        Ok(Self {
            ids,
            includes,
            results_set: false,
            results: None,
        })
    }

    /// Port of `CreateRequest`: `None` when the session already has everything.
    pub(crate) fn create_request(
        &self,
        session: &mut AdvancedSessionOperations,
    ) -> Result<Option<GetDocumentsCommand>> {
        if self.ids.is_empty() || session.check_if_id_already_included(&self.ids, &self.includes) {
            return Ok(None);
        }
        session.increment_request_count()?;
        tracing::debug!(ids = ?self.ids, "requesting documents");
        let command = if self.ids.len() == 1 {
            GetDocumentsCommand::new(self.ids[0].clone())
        } else {
            GetDocumentsCommand::with_ids(self.ids.iter().cloned())?
        };
        let mut command = command.includes(self.includes.iter().cloned());
        command.set_transaction_mode(session.transaction_mode);
        Ok(Some(command))
    }

    /// Port of `SetResult`.
    pub(crate) fn set_result(
        &mut self,
        session: &mut AdvancedSessionOperations,
        result: Option<GetDocumentsResult>,
    ) -> Result<()> {
        self.results_set = true;
        if session.no_tracking {
            self.results = result;
            return Ok(());
        }
        let Some(result) = result else {
            for id in &self.ids {
                session.register_missing(id);
            }
            return Ok(());
        };
        session.register_includes(&result.includes);
        let mut returned = HashSet::new();
        for document in &result.results {
            if document.is_null() {
                continue;
            }
            let id = session.add_loaded_document(document)?;
            returned.insert(id_key(&id));
        }
        for id in &self.ids {
            if !returned.contains(&id_key(id)) && session.tracked_key(id).is_none() {
                session.register_missing(id);
            }
        }
        session.register_missing_includes(&result.results, &result.includes, &self.includes);
        Ok(())
    }

    fn assert_results_set(&self, what: &str) -> Result<()> {
        if !self.results_set && !self.ids.is_empty() {
            return Err(Error::invalid_operation(format!(
                "Cannot execute '{what}' before operation execution."
            )));
        }
        Ok(())
    }

    /// Port of `GetDocument<T>()`.
    pub(crate) fn get_document<T: Document>(
        &self,
        session: &mut AdvancedSessionOperations,
    ) -> Result<Option<Doc<T>>> {
        if session.no_tracking {
            self.assert_results_set("get_document")?;
            let Some(document) = self
                .results
                .as_ref()
                .and_then(|r| r.results.first())
                .filter(|d| !d.is_null())
            else {
                return Ok(None);
            };
            return session.track_entity(document.clone(), true).map(Some);
        }
        match self.ids.first() {
            Some(id) => session.get_tracked_document(id),
            None => Ok(None),
        }
    }

    /// Port of `GetDocuments<T>()`: every requested id, with `None` for missing documents.
    pub(crate) fn get_documents<T: Document>(
        &self,
        session: &mut AdvancedSessionOperations,
    ) -> Result<HashMap<String, Option<Doc<T>>>> {
        let mut final_results = HashMap::with_capacity(self.ids.len());
        if session.no_tracking {
            self.assert_results_set("get_documents")?;
            let mut by_key: HashMap<String, Doc<T>> = HashMap::new();
            if let Some(results) = &self.results {
                for document in results.results.iter().filter(|d| !d.is_null()) {
                    let doc: Doc<T> = session.track_entity(document.clone(), true)?;
                    if let Some(id) = doc.id() {
                        by_key.insert(id_key(&id), doc);
                    }
                }
            }
            for id in &self.ids {
                final_results.insert(id.clone(), by_key.remove(&id_key(id)));
            }
            return Ok(final_results);
        }
        for id in &self.ids {
            let doc = session.get_tracked_document(id)?;
            final_results.insert(id.clone(), doc);
        }
        Ok(final_results)
    }
}
