//! Port of `Raven.Client/Documents/Session/Operations/Lazy/LazyLoadOperation.cs`.

use super::{LazyOperation, LazySlot};
use crate::documents::commands::GetDocumentsResult;
use crate::documents::commands::multi_get::{GetRequest, GetResponse};
use crate::documents::session::document::Document;
use crate::documents::session::operations::load_operation::LoadOperation;
use crate::documents::session::{AdvancedSessionOperations, Doc};
use crate::exceptions::Result;
use crate::util::escape_data_string;
use std::collections::HashMap;
use std::sync::Arc;

/// Where the result goes: one entity (C#'s `Lazy<T>` reading the first value) or the map of
/// every requested id.
enum Target<T> {
    Single(Arc<LazySlot<Option<Doc<T>>>>),
    Many(Arc<LazySlot<HashMap<String, Option<Doc<T>>>>>),
}

/// Port of `LazyLoadOperation<T>`.
pub(crate) struct LazyLoadOperation<T> {
    load: LoadOperation,
    already_in_session: Vec<String>,
    target: Target<T>,
    requires_retry: bool,
}

impl<T: Document> LazyLoadOperation<T> {
    /// A lazy load of one id (`ById`).
    pub(crate) fn single(load: LoadOperation, slot: Arc<LazySlot<Option<Doc<T>>>>) -> Self {
        Self::new(load, Target::Single(slot))
    }

    /// A lazy load of several ids (`ByIds`).
    pub(crate) fn many(
        load: LoadOperation,
        slot: Arc<LazySlot<HashMap<String, Option<Doc<T>>>>>,
    ) -> Self {
        Self::new(load, Target::Many(slot))
    }

    fn new(load: LoadOperation, target: Target<T>) -> Self {
        Self {
            load,
            already_in_session: Vec::new(),
            target,
            requires_retry: false,
        }
    }

    /// Port of `Result = _loadOperation.GetDocuments<T>()`.
    fn set_result(&self, session: &mut AdvancedSessionOperations) -> Result<()> {
        match &self.target {
            Target::Single(slot) => slot.set(self.load.get_document(session)?),
            Target::Many(slot) => slot.set(self.load.get_documents(session)?),
        }
        Ok(())
    }
}

impl<T: Document> LazyOperation for LazyLoadOperation<T> {
    fn create_request(
        &mut self,
        session: &mut AdvancedSessionOperations,
    ) -> Result<Option<GetRequest>> {
        // C# writes the include paths unescaped.
        let mut query = String::from("?");
        for include in self.load.includes() {
            query.push_str("&include=");
            query.push_str(include);
        }
        let mut has_items = false;
        self.already_in_session.clear();
        for id in self.load.ids() {
            if session.is_loaded_or_deleted(id) {
                self.already_in_session.push(id.clone());
            } else {
                has_items = true;
                query.push_str("&id=");
                query.push_str(&escape_data_string(id));
            }
        }
        if !has_items {
            // No need to hit the server.
            self.set_result(session)?;
            return Ok(None);
        }
        Ok(Some(GetRequest::new("/docs").query(query)))
    }

    fn handle_response(
        &mut self,
        session: &mut AdvancedSessionOperations,
        response: &GetResponse,
    ) -> Result<()> {
        if response.force_retry {
            self.requires_retry = true;
            return Ok(());
        }
        // C# never resets it; a later answer without `ForceRetry` completes the operation.
        self.requires_retry = false;
        let result: Option<GetDocumentsResult> = response.result_as()?;
        self.load.set_result(session, result)?;
        self.set_result(session)
    }

    fn requires_retry(&self) -> bool {
        self.requires_retry
    }
}
